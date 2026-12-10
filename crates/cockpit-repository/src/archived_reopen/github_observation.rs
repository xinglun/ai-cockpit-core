use super::{ObserverError, finish_commit, git_output, local_observation_git, refuse};
use cockpit_protocol::superseded_review::{HostedReview, ReviewProvider};
use std::path::Path;
use std::process::Command;

mod selected_destination_rule;
use selected_destination_rule::may_observe_legacy_reopen;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct LegacyGithubDestination {
    remote: String,
    review: HostedReview,
}

impl LegacyGithubDestination {
    pub(super) fn repository(&self) -> &str {
        self.review.project()
    }
}

pub(super) fn bound_github_destination(
    root: &Path,
    work_item_id: &str,
) -> Result<LegacyGithubDestination, ObserverError> {
    let unavailable = |reason: &str| {
        refuse(
            root,
            format!(
                "legacy_reopen_destination_unavailable: {reason}. Preserve the archive; don't change remotes or archived files to force a match. If a current authorized successor exists, continue via work-item recover; otherwise request an explicitly authorized successor from the preserved materials"
            ),
        )
    };
    let archive = root.join(".ai/work-items/archive");
    let manifest = super::read_json(&archive.join(format!("{work_item_id}.archive.json")))?;
    let verified =
        super::verify_archive_manifest_with_report_options(root, work_item_id, &manifest, None)?;
    let archived =
        super::read_contract_document(&archive.join(format!("{work_item_id}.contract.json")))?;
    if archived.digest != verified.archived_contract_digest {
        return Err(unavailable(
            "the archived Contract changed while reading its binding",
        ));
    }
    let sidecar =
        crate::resource_lifecycle::archived_resource_context_binding_path(root, work_item_id);
    match std::fs::symlink_metadata(&sidecar) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        _ => {
            return Err(unavailable(
                "a post-archive resource record exists and cannot safely follow a reopened Work Item; the original records were not moved",
            ));
        }
    }
    let context = archived.contract.resource_context.ok_or_else(|| {
        unavailable(
            "the verified original archived Contract does not identify a hosted destination",
        )
    })?;
    let review = HostedReview::parse(&context.provider, &context.pull_request)
        .filter(|review| review.provider() == ReviewProvider::Github);
    let source = cockpit_git::GitRepository::discover(root)
        .ok()
        .and_then(|git| git.unique_fetch_remote_url(&context.base_remote));
    if !may_observe_legacy_reopen!(
        !context.is_provisional(),
        review.is_some(),
        review
            .as_ref()
            .zip(source.as_deref())
            .is_some_and(|(review, source)| review.matches_configured_fetch_url(source))
    ) {
        return Err(unavailable(
            "the exact bound provider or unique fetch remote is unsupported, missing, or points at a different project",
        ));
    }
    Ok(LegacyGithubDestination {
        remote: context.base_remote,
        review: review.ok_or_else(|| unavailable("the review target was not verified"))?,
    })
}

pub enum QueryFailure {
    NotFound,
    Unknown(String),
}

#[doc(hidden)]
pub type GithubQuery<'a> = &'a dyn Fn(&str, &str) -> Result<String, QueryFailure>;

pub(super) fn gh_query(path: &str, jq: &str) -> Result<String, QueryFailure> {
    let output = Command::new("gh")
        .args(["api", path, "--hostname", "github.com", "--jq", jq])
        .output()
        .map_err(|error| QueryFailure::Unknown(format!("cannot start gh: {error}")))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned());
    }
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    if text.contains("HTTP 404") {
        Err(QueryFailure::NotFound)
    } else {
        Err(QueryFailure::Unknown(
            text.trim().chars().take(300).collect(),
        ))
    }
}

pub(super) struct Observed {
    destination: LegacyGithubDestination,
    pub(super) default_ref: String,
    pub(super) default_commit: String,
    pub(super) tag_commit: String,
    local_tag: LocalTag,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum LocalTag {
    Absent,
    Commit { object: String, commit: String },
}

fn git_read_ref(root: &Path, args: &[&str]) -> Result<String, ObserverError> {
    let unknown = || {
        refuse(
            root,
            "local release reference is unknown; preserve the archive and re-observe it before retrying",
        )
    };
    let output = local_observation_git()
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|_| unknown())?;
    if !output.status.success() || !output.stderr.is_empty() {
        return Err(unknown());
    }
    String::from_utf8(output.stdout).map_err(|_| unknown())
}

fn git_oid(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && value.bytes().any(|b| b != b'0')
}

fn exact_ref_object(root: &Path, reference: &str) -> Result<Option<String>, ObserverError> {
    let listing = git_read_ref(
        root,
        &[
            "for-each-ref",
            "--format=%(refname)%09%(objectname)",
            reference,
        ],
    )?;
    let mut found = None;
    for result in listing.lines() {
        let (name, object) = result.split_once('\t').ok_or_else(|| refuse(
            root,
            "local release reference is malformed; preserve the archive and re-observe before retrying",
        ))?;
        if name == reference && (!git_oid(object) || found.replace(object.to_owned()).is_some()) {
            return Err(refuse(
                root,
                "local release reference is not unique or valid",
            ));
        }
    }
    Ok(found)
}

pub(super) fn local_tag(root: &Path, tag: &str) -> Result<LocalTag, ObserverError> {
    let reference = format!("refs/tags/{tag}");
    let Some(object) = exact_ref_object(root, &reference)? else {
        return Ok(LocalTag::Absent);
    };
    let expression = format!("{object}^{{commit}}");
    let commit = git_read_ref(root, &["rev-parse", "--verify", "--end-of-options", &expression])
        .map_err(|_| refuse(root, "existing local release tag does not identify a readable commit; leave it and the archive unchanged"))?;
    let commit = commit.trim_end_matches(['\r', '\n']);
    if !git_oid(commit) || exact_ref_object(root, &reference)?.as_ref() != Some(&object) {
        return Err(refuse(
            root,
            "local release tag changed during observation; leave it and the archive unchanged",
        ));
    }
    Ok(LocalTag::Commit {
        object,
        commit: commit.to_owned(),
    })
}

impl Observed {
    pub(super) fn repository(&self) -> &str {
        self.destination.repository()
    }

    pub(super) fn require_current_local_refs(
        &self,
        root: &Path,
        work_item_id: &str,
        tag: &str,
    ) -> Result<(), ObserverError> {
        if bound_github_destination(root, work_item_id)? != self.destination
            || exact_ref_object(root, &self.default_ref)?.as_ref() != Some(&self.default_commit)
            || finish_commit(root, work_item_id)? != self.tag_commit
            || local_tag(root, tag)? != self.local_tag
        {
            return Err(refuse(
                root,
                "release references changed after observation; the archive was not reopened. Re-observe before retrying, or use an already authorized successor via work-item recover",
            ));
        }
        Ok(())
    }
}

pub(super) fn observe_github(
    root: &Path,
    work_item_id: &str,
    tag: &str,
    query: GithubQuery<'_>,
    destination: LegacyGithubDestination,
) -> Result<Observed, ObserverError> {
    let decisions = root.join(".ai/decisions");
    let tag_ok = !tag.is_empty()
        && tag.len() <= 64
        && !tag.starts_with('-')
        && tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !tag_ok {
        return Err(refuse(decisions, "releaseTag is malformed"));
    }
    let finish = finish_commit(root, work_item_id)?;
    let local_tag = local_tag(root, tag)?;
    if let LocalTag::Commit { commit, .. } = &local_tag
        && commit != &finish
    {
        return Err(refuse(
            decisions,
            format!(
                "local tag `{tag}` peels to {commit}, not this Work Item's finish commit {finish}; the tag does not belong to this Work Item"
            ),
        ));
    }
    let slug = destination.repository();
    let unknown = |what: &str, failure: QueryFailure| match failure {
        QueryFailure::NotFound => refuse(
            decisions.clone(),
            format!("{what}: the service reports the repository or ref does not exist"),
        ),
        QueryFailure::Unknown(message) => refuse(
            decisions.clone(),
            format!(
                "{what} is unknown ({message}); stopping, because an unanswered query is never evidence of absence"
            ),
        ),
    };
    let default_name = query(&format!("repos/{slug}"), ".default_branch")
        .map_err(|failure| unknown("GitHub default branch query", failure))?;
    if default_name.is_empty() {
        return Err(refuse(decisions, "GitHub returned no default branch"));
    }
    let default_commit = query(
        &format!("repos/{slug}/branches/{default_name}"),
        ".commit.sha",
    )
    .map_err(|failure| unknown("GitHub default branch commit query", failure))?;
    let default_ref = format!("refs/remotes/{}/{default_name}", destination.remote);
    let local_default = exact_ref_object(root, &default_ref)?;
    if local_default.as_deref() != Some(default_commit.as_str()) {
        return Err(refuse(
            decisions,
            format!(
                "GitHub default branch `{default_name}` is at {default_commit} but this checkout's \
                 {default_ref} is {}; fetch and retry",
                local_default.as_deref().unwrap_or("missing")
            ),
        ));
    }
    match query(&format!("repos/{slug}/releases/tags/{tag}"), ".tag_name") {
        Err(QueryFailure::NotFound) => {}
        Ok(_) => {
            return Err(refuse(
                decisions,
                format!("an existing GitHub Release for `{tag}` is immutable"),
            ));
        }
        Err(failure) => return Err(unknown("GitHub Release lookup", failure)),
    }
    let remote_tag = match query(&format!("repos/{slug}/git/ref/tags/{tag}"), ".object.sha") {
        Err(QueryFailure::NotFound) => None,
        Ok(_) => Some(
            query(&format!("repos/{slug}/commits/refs/tags/{tag}"), ".sha")
                .map_err(|failure| unknown("GitHub tag commit query", failure))?,
        ),
        Err(failure) => return Err(unknown("GitHub tag query", failure)),
    };
    if let Some(remote) = remote_tag.as_deref()
        && remote != finish
    {
        return Err(refuse(
            decisions,
            format!(
                "GitHub tag `{tag}` peels to {remote}, not this Work Item's finish commit {finish}"
            ),
        ));
    }
    if local_tag == LocalTag::Absent && remote_tag.is_none() {
        let declared =
            git_output(root, &["show", &format!("{finish}:Cargo.toml")]).and_then(|manifest| {
                let section = manifest.split("[workspace.package]").nth(1)?;
                let section = section.split("\n[").next()?;
                section.lines().find_map(|line| {
                    let value = line.trim().strip_prefix("version")?.trim_start();
                    let value = value.strip_prefix('=')?.trim();
                    Some(value.trim_matches('"').to_owned())
                })
            });
        if declared.as_deref().map(|version| format!("v{version}")) != Some(tag.to_owned()) {
            return Err(refuse(
                decisions,
                format!(
                    "tag `{tag}` exists neither here nor on GitHub and is not the release \
                     declared by the finish commit ({}); refusing to treat an unknown name as absent",
                    declared.as_deref().unwrap_or("no workspace version")
                ),
            ));
        }
    }
    Ok(Observed {
        destination,
        default_ref,
        default_commit,
        tag_commit: finish,
        local_tag,
    })
}

pub(super) fn verified_ci_failures(
    root: &Path,
    slug: &str,
    commit: &str,
    query: GithubQuery<'_>,
) -> Result<Vec<String>, ObserverError> {
    let decisions = root.join(".ai/decisions");
    let listing = query(
        &format!("repos/{slug}/actions/runs?head_sha={commit}&per_page=100"),
        r#".workflow_runs[] | [.status, (.conclusion // ""), .html_url] | @tsv"#,
    )
    .map_err(|failure| match failure {
        QueryFailure::NotFound => refuse(decisions.clone(), "GitHub reports no such repository"),
        QueryFailure::Unknown(message) => refuse(
            decisions.clone(),
            format!("the hosted CI query is unknown ({message}); stopping, no failure is assumed"),
        ),
    })?;
    let mut failures = Vec::new();
    let mut total = 0usize;
    for line in listing.lines().filter(|line| !line.trim().is_empty()) {
        let mut fields = line.split('\t');
        let (Some(status), Some(conclusion), Some(url)) =
            (fields.next(), fields.next(), fields.next())
        else {
            return Err(refuse(decisions, "the hosted CI answer is malformed"));
        };
        total += 1;
        if status != "completed" {
            return Err(refuse(
                decisions,
                format!(
                    "a hosted CI execution for {commit} is still {status}; wait for the result"
                ),
            ));
        }
        if !url.starts_with(&format!("https://github.com/{slug}/actions/runs/")) {
            return Err(refuse(
                decisions,
                "a hosted CI execution has an unexpected address",
            ));
        }
        if matches!(conclusion, "failure" | "timed_out") {
            failures.push(url.to_owned());
        }
    }
    if total == 0 {
        return Err(refuse(
            decisions,
            format!(
                "GitHub has no hosted CI execution for {commit}; push it and wait for the result"
            ),
        ));
    }
    if failures.is_empty() {
        return Err(refuse(
            decisions,
            format!("no hosted CI execution for {commit} failed; there is nothing to repair"),
        ));
    }
    Ok(failures)
}
