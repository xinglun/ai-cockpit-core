use anyhow::{Context, Result, ensure};
use cockpit_protocol::source_release::{
    MergedSourceObservation, SourceCiObservation, SourceReleaseEvidence, SourceReleaseTarget,
    check_source_release_observations,
};
use serde::Deserialize;
use std::num::NonZeroU64;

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
}

fn verify_required_jobs(result: &Jobs) -> Result<()> {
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
                job.status == "completed" && job.conclusion.as_deref() == Some("success")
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
    ensure!(
        workflow.id == target.required_workflow
            && workflow.path == CI_PATH
            && run.path == CI_PATH
            && run.id == run_id
            && run.head_sha == pull.head.sha,
        "provider run identity does not match the required CI workflow"
    );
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
        value.len() == 40
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            && value.bytes().any(|byte| byte != b'0'),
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
    let output = std::process::Command::new("gh")
        .current_dir(root)
        .args(["api", "--hostname", "github.com", endpoint])
        .output()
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
    let status = std::process::Command::new("gh")
        .current_dir(root)
        .args(["run", "download"])
        .arg(run_id.to_string())
        .args([
            "--repo",
            repository,
            "--name",
            "ci-quality-revision-binding",
            "--dir",
        ])
        .arg(directory.path())
        .status()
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
    verify_required_jobs(&jobs)?;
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
    verify_provider_source(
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
    )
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
    let prefix = format!("repos/{repository}/releases");
    if let Some(previous) = previous {
        let parts = |tag: &str| -> Option<Vec<u64>> {
            if !super::canonical_tag(tag) {
                return None;
            }
            tag.strip_prefix('v')?
                .split('.')
                .map(|part| part.parse().ok())
                .collect()
        };
        ensure!(
            parts(previous)
                .zip(parts(next))
                .is_some_and(|(old, new)| old < new),
            "previous release version must be earlier than the planned tag"
        );
        #[derive(Deserialize)]
        struct PublishedRelease {
            tag_name: String,
            draft: bool,
            prerelease: bool,
        }
        let release: PublishedRelease = github_json(root, &format!("{prefix}/tags/{previous}"))?;
        ensure!(
            release.tag_name == previous && !release.draft && !release.prerelease,
            "previous release must be the requested published stable release"
        );
    } else {
        let result = std::process::Command::new("gh")
            .current_dir(root)
            .args([
                "api",
                "--hostname",
                "github.com",
                "--paginate",
                "--slurp",
                &prefix,
            ])
            .output()
            .context("read first-release inventory from GitHub")?;
        ensure!(
            result.status.success() && super::first_release_inventory_is_empty(&result.stdout),
            "previous tag may be omitted only for a verified first publication"
        );
    }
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
        head_revision: evidence.target.source_revision.clone(),
        source_revision: evidence.target.source_revision.clone(),
        base_revision: evidence.base_revision.clone(),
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn proof() -> (SourceReleaseTarget, NonZeroU64, ObservedSource) {
        let base = "a".repeat(40);
        let head = "b".repeat(40);
        let merge = "c".repeat(40);
        let test = "d".repeat(40);
        let tree = "e".repeat(40);
        let from = |value| serde_json::from_value(value);
        let repository = from(json!({ "id": 11, "default_branch": "main" })).unwrap();
        let facts = ObservedSource {
            repository,
            pull: serde_json::from_value(json!({
                "number": 12, "merged": true, "state": "closed", "merge_commit_sha": merge,
                "base": { "ref": "main", "sha": base, "repo": { "id": 11 } },
                "head": { "ref": "change", "sha": head, "repo": { "id": 11 } },
            })).unwrap(),
            merge: serde_json::from_value(json!({
                "sha": merge, "tree": { "sha": tree },
                "parents": [{ "sha": base }, { "sha": head }],
            })).unwrap(),
            workflow: serde_json::from_value(json!({ "id": 13, "path": CI_PATH })).unwrap(),
            run: serde_json::from_value(json!({
                "id": 14, "workflow_id": 13, "run_attempt": 1, "path": CI_PATH, "repository": { "id": 11 },
                "head_sha": head, "event": "pull_request", "status": "completed",
                "conclusion": "success", "pull_requests": []
            })).unwrap(),
            binding: serde_json::from_value(json!({
                "schemaVersion": 1, "kind": "ci_revision_binding", "eventName": "pull_request",
                "sourceHeadRevision": head, "routeHeadRevision": head, "testedRevision": test,
                "eventBaseRevision": base, "testedBaseRevision": base, "testedParents": [base, head],
            })).unwrap(),
            tested: serde_json::from_value(json!({
                "sha": test, "tree": { "sha": tree },
                "parents": [{ "sha": base }, { "sha": head }],
            })).unwrap(),
        };
        (
            SourceReleaseTarget {
                repository_id: facts.repository.id,
                default_branch: "main".into(),
                source_revision: merge,
                source_tree: tree,
                pull_request: facts.pull.number,
                required_workflow: facts.workflow.id,
            },
            facts.run.id,
            facts,
        )
    }

    #[test]
    fn dispatch_authority_is_independent_of_the_green_ci_evidence() {
        let (target, run, _) = proof();
        let attempt = NonZeroU64::new(1).unwrap();
        let mut facts: ReleaseRun = serde_json::from_value(json!({
            "id": run, "run_attempt": attempt, "event": "workflow_dispatch",
            "path": ".github/workflows/release.yml", "head_branch": "main",
            "head_sha": target.source_revision, "repository": { "id": target.repository_id },
            "actor": { "login": "maintainer", "type": "User" },
            "triggering_actor": { "login": "maintainer", "type": "User" },
        }))
        .unwrap();
        validate_dispatch(&facts, &target, run, attempt, "maintainer", "admin").unwrap();
        assert!(validate_dispatch(&facts, &target, run, attempt, "maintainer", "write").is_err());
        assert!(validate_dispatch(&facts, &target, run, attempt, "unrelated", "admin").is_err());
        facts.triggering_actor.login = "different-actor".into();
        assert!(validate_dispatch(&facts, &target, run, attempt, "maintainer", "admin").is_err());
    }

    #[test]
    fn accepts_realistic_shape_without_run_pull_request_list() {
        let (target, run, facts) = proof();
        verify_provider_source(&target, run, facts).unwrap();
    }

    #[test]
    fn refuses_artifact_or_independent_tested_tree_substitution() {
        let (target, run, mut facts) = proof();
        facts.binding.tested_revision = "f".repeat(40);
        assert!(verify_provider_source(&target, run, facts).is_err());

        let (target, run, mut facts) = proof();
        facts.tested.tree.sha = "f".repeat(40);
        assert!(verify_provider_source(&target, run, facts).is_err());
    }

    #[test]
    fn refuses_a_green_run_with_an_omitted_or_skipped_required_job() {
        let mut result = Jobs {
            total_count: REQUIRED_CI_JOBS.len(),
            jobs: REQUIRED_CI_JOBS
                .iter()
                .map(|name| Job {
                    name: (*name).to_owned(),
                    status: "completed".into(),
                    conclusion: Some("success".into()),
                })
                .collect(),
        };
        verify_required_jobs(&result).unwrap();
        result.jobs[0].conclusion = Some("skipped".into());
        assert!(verify_required_jobs(&result).is_err());
        result.jobs.remove(0);
        result.total_count -= 1;
        assert!(verify_required_jobs(&result).is_err());
    }

    #[test]
    fn refuses_same_repository_wrong_workflow_and_wrong_run() {
        let (target, run, mut facts) = proof();
        facts.run.path = ".github/workflows/release.yml".into();
        assert!(verify_provider_source(&target, run, facts).is_err());

        let (target, _, facts) = proof();
        assert!(verify_provider_source(&target, NonZeroU64::new(99).unwrap(), facts).is_err());
    }
}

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

fn validate_dispatch(
    facts: &ReleaseRun,
    target: &SourceReleaseTarget,
    run_id: NonZeroU64,
    attempt: NonZeroU64,
    actor: &str,
    permission: &str,
) -> Result<()> {
    ensure!(
        facts.id == run_id
            && facts.run_attempt == attempt
            && facts.event == "workflow_dispatch"
            && facts.path == ".github/workflows/release.yml"
            && facts.repository.id == target.repository_id
            && facts.head_branch == target.default_branch
            && facts.head_sha == target.source_revision,
        "the authenticated release run does not bind the repository and default-branch source"
    );
    ensure!(
        facts.actor.kind == "User"
            && facts.triggering_actor.kind == "User"
            && facts.actor.login == actor
            && facts.triggering_actor.login == actor
            && matches!(permission, "admin" | "maintain"),
        "source-only publication requires an authenticated authorized release initiator"
    );
    Ok(())
}

fn verify_dispatch(
    root: &std::path::Path,
    repository: &str,
    target: &SourceReleaseTarget,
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
        required("GITHUB_SHA")? == target.source_revision
            && required("GITHUB_REF")? == format!("refs/heads/{}", target.default_branch)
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
    validate_dispatch(&run, target, run_id, attempt, &actor, role)
}

pub(super) fn resolve_authenticated_dispatch(
    root: &std::path::Path,
    options: &super::Options,
    pull_request: NonZeroU64,
    ci_run: NonZeroU64,
) -> Result<cockpit_protocol::ReleasePlanEnvelope> {
    ensure!(
        options.event == "workflow_dispatch"
            && options.publish_candidate
                == if options.source_only_preview {
                    "false"
                } else {
                    "true"
                }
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
            && options.release_source_revision.is_none(),
        "source-only release requires an explicit full-publication dispatch without managed or recovery inputs"
    );
    let repository = std::env::var("GITHUB_REPOSITORY")?;
    let repository = repository_path(&repository)?;
    let tag = &options.to_tag;
    let evidence = observe_and_verify(root, repository, &options.head, pull_request, ci_run)?;
    let version = cockpit_release::version_consistency::validate_generated_region_versions(root)?;
    let resolved_tag = tag_state(root, tag, &evidence.target.source_revision)?;
    ensure!(
        tag.strip_prefix('v') == Some(version.as_str())
            && (options.source_only_preview || resolved_tag == "bound"),
        "formal release requires an immutable tag bound to the verified source and version"
    );
    cockpit_release::workflow_targets::check_official_targets(&std::fs::read_to_string(
        root.join(".github/workflows/release.yml"),
    )?)
    .map_err(anyhow::Error::msg)?;
    let predecessor = (!options.from_tag.is_empty()).then(|| options.from_tag.clone());
    verify_predecessor(root, repository, predecessor.as_deref(), tag)?;
    verify_dispatch(root, repository, &evidence.target)?;
    resolve_source_only_plan(evidence, tag, predecessor, options.source_only_preview)
}
