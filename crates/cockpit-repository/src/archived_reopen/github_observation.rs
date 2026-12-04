use super::{ObserverError, finish_commit, git_output, refuse};
use std::path::Path;
use std::process::Command;

pub enum QueryFailure {
    NotFound,
    Unknown(String),
}

#[doc(hidden)]
pub type GithubQuery<'a> = &'a dyn Fn(&str, &str) -> Result<String, QueryFailure>;

pub(super) fn gh_query(path: &str, jq: &str) -> Result<String, QueryFailure> {
    let output = Command::new("gh")
        .args(["api", path, "--jq", jq])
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
    pub(super) repository: String,
    pub(super) default_ref: String,
    pub(super) default_commit: String,
    pub(super) tag_commit: String,
}

pub(super) fn github_slug(root: &Path) -> Result<String, ObserverError> {
    let url = git_output(root, &["remote", "get-url", "origin"]).unwrap_or_default();
    let trimmed = url.trim_end_matches('/').trim_end_matches(".git");
    let tail = trimmed
        .strip_prefix("https://github.com/")
        .or_else(|| trimmed.strip_prefix("git@github.com:"))
        .or_else(|| trimmed.strip_prefix("ssh://git@github.com/"));
    match tail {
        Some(slug) if slug.split('/').count() == 2 && !slug.contains(char::is_whitespace) => {
            Ok(slug.to_owned())
        }
        _ => Err(refuse(
            root,
            "the `origin` remote is not a GitHub repository URL, so the default branch and \
             Release cannot be observed",
        )),
    }
}

pub(super) fn observe_github(
    root: &Path,
    work_item_id: &str,
    tag: &str,
    query: GithubQuery<'_>,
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
    let slug = github_slug(root)?;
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
    let default_ref = format!("refs/remotes/origin/{default_name}");
    let local_default = git_output(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{default_ref}^{{commit}}"),
        ],
    );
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
    let finish = finish_commit(root, work_item_id)?;
    let local_tag = git_output(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/tags/{tag}^{{commit}}"),
        ],
    );
    if let Some(local) = local_tag.as_deref()
        && local != finish
    {
        return Err(refuse(
            decisions,
            format!(
                "tag `{tag}` peels to {local} here but this Work Item's finish commit is {finish}; \
                 the tag does not belong to this Work Item"
            ),
        ));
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
    if local_tag.is_none() && remote_tag.is_none() {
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
        repository: slug,
        default_ref,
        default_commit,
        tag_commit: finish,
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
