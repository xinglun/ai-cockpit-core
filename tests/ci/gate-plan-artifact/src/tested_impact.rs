use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    env,
    io::Read,
    path::{Component, Path, PathBuf},
};

pub(crate) const MAX_GIT_OUTPUT: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ChangeKind {
    Added,
    Modified,
    Deleted,
    TypeChanged,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SourceChange {
    pub(crate) path: String,
    pub(crate) kind: ChangeKind,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VerifiedTestedChanges {
    pub(crate) base: String,
    pub(crate) tested_revision: String,
    pub(crate) tested_tree: String,
    pub(crate) changes: Vec<SourceChange>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ImpactUnavailable {
    UnboundTestedCheckout,
    UnsupportedRoute,
    UnconfirmedPullRequestLineage,
    UnconfirmedPushRange,
    UnavailableGitObject,
    UnavailableDiff,
    UnclassifiedDiff,
}

pub(crate) fn is_commit_id(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn checked_path(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && path
            .split('/')
            .all(|component| !matches!(component, "" | "." | "..") && component.trim() == component)
}

fn changes(raw: &[u8]) -> Result<Vec<SourceChange>, ImpactUnavailable> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let fields = std::str::from_utf8(raw)
        .ok()
        .and_then(|text| text.strip_suffix('\0'))
        .ok_or(ImpactUnavailable::UnclassifiedDiff)?;
    let mut entries = fields.split('\0');
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    while let Some(kind) = entries.next() {
        let kind = match kind {
            "A" => ChangeKind::Added,
            "M" => ChangeKind::Modified,
            "D" => ChangeKind::Deleted,
            "T" => ChangeKind::TypeChanged,
            _ => return Err(ImpactUnavailable::UnclassifiedDiff),
        };
        let path = entries.next().ok_or(ImpactUnavailable::UnclassifiedDiff)?;
        if !checked_path(path) || !seen.insert(path) {
            return Err(ImpactUnavailable::UnclassifiedDiff);
        }
        result.push(SourceChange {
            path: path.into(),
            kind,
        });
    }
    Ok(result)
}

pub(crate) fn verify_with_git_reader(
    revision: &str,
    plan: &Value,
    quality: &Value,
    trusted_push_event: Option<&Value>,
    read_git: impl Fn(&[&str]) -> Option<Vec<u8>>,
) -> Result<VerifiedTestedChanges, ImpactUnavailable> {
    let checked_out = || {
        let bytes = read_git(&["rev-parse", "--verify", "HEAD"])?;
        Some(String::from_utf8(bytes).ok()?.trim().to_owned())
    };
    if !is_commit_id(revision)
        || quality["schemaVersion"] != 1
        || quality["kind"] != "ci_revision_binding"
        || quality["testedRevision"] != revision
        || quality["routeHeadRevision"] != plan["headRevision"]
        || checked_out().as_deref() != Some(revision)
    {
        return Err(ImpactUnavailable::UnboundTestedCheckout);
    }
    let raw = read_git(&["cat-file", "commit", revision])
        .ok_or(ImpactUnavailable::UnavailableGitObject)?;
    let header_end = raw
        .windows(2)
        .position(|bytes| bytes == b"\n\n")
        .ok_or(ImpactUnavailable::UnavailableGitObject)?;
    let headers = std::str::from_utf8(&raw[..header_end])
        .map_err(|_| ImpactUnavailable::UnavailableGitObject)?;
    let tested_tree = headers
        .lines()
        .find_map(|line| line.strip_prefix("tree "))
        .filter(|tree| is_commit_id(tree))
        .ok_or(ImpactUnavailable::UnavailableGitObject)?;
    let ancestor = |before: &str, after: &str| {
        is_commit_id(before)
            && is_commit_id(after)
            && read_git(&["merge-base", "--is-ancestor", before, after]).is_some()
    };
    let base = match (quality["eventName"].as_str(), plan["stage"].as_str()) {
        (Some("pull_request"), Some("pull_request")) => {
            let parents = headers
                .lines()
                .filter_map(|line| line.strip_prefix("parent "))
                .collect::<Vec<_>>();
            let [first, second] = parents.as_slice() else {
                return Err(ImpactUnavailable::UnconfirmedPullRequestLineage);
            };
            let event_base = quality["eventBaseRevision"]
                .as_str()
                .ok_or(ImpactUnavailable::UnconfirmedPullRequestLineage)?;
            if !is_commit_id(first)
                || !is_commit_id(second)
                || quality["testedParents"] != json!(parents)
                || quality["testedBaseRevision"] != *first
                || quality["sourceHeadRevision"] != *second
                || plan["headRevision"] != *second
                || !ancestor(event_base, first)
            {
                return Err(ImpactUnavailable::UnconfirmedPullRequestLineage);
            }
            *first
        }
        (Some("push"), Some("merge")) => {
            let event = trusted_push_event.ok_or(ImpactUnavailable::UnconfirmedPushRange)?;
            let before = event["before"]
                .as_str()
                .ok_or(ImpactUnavailable::UnconfirmedPushRange)?;
            if event["after"] != revision
                || quality["sourceHeadRevision"] != revision
                || plan["headRevision"] != revision
                || plan["baseRevision"] != before
                || before == revision
                || !ancestor(before, revision)
            {
                return Err(ImpactUnavailable::UnconfirmedPushRange);
            }
            before
        }
        _ => return Err(ImpactUnavailable::UnsupportedRoute),
    };
    let raw = read_git(
        &[
            "diff",
            "--name-status",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=none",
            "-z",
            base,
            revision,
            "--",
        ],
    )
    .ok_or(ImpactUnavailable::UnavailableDiff)?;
    if checked_out().as_deref() != Some(revision) {
        return Err(ImpactUnavailable::UnboundTestedCheckout);
    }
    Ok(VerifiedTestedChanges {
        base: base.into(),
        tested_revision: revision.into(),
        tested_tree: tested_tree.into(),
        changes: changes(&raw)?,
    })
}

pub(crate) fn trusted_actions_event(
    revision: &str,
    event: &str,
    expected_alias: Option<&Path>,
) -> Option<Value> {
    if env::var("GITHUB_ACTIONS").ok()?.as_str() != "true"
        || env::var("GITHUB_EVENT_NAME").ok()?.as_str() != event
        || env::var("GITHUB_SHA").ok()?.as_str() != revision
    {
        return None;
    }
    let path = PathBuf::from(env::var_os("GITHUB_EVENT_PATH")?);
    let runner_input = PathBuf::from(env::var_os("RUNNER_TEMP")?);
    let runner = runner_input.canonicalize().ok()?;
    if expected_alias.is_some_and(|alias| alias != path) {
        return None;
    }
    let relative = path
        .strip_prefix(&runner_input)
        .or_else(|_| path.strip_prefix(&runner))
        .ok()?;
    if path.canonicalize().ok()? != runner.join(relative) {
        return None;
    }
    let mut components = relative.components().peekable();
    let mut directory = Dir::open_ambient_dir(&runner, ambient_authority()).ok()?;
    while let Some(Component::Normal(name)) = components.next() {
        if components.peek().is_some() {
            directory = directory.open_dir_nofollow(name).ok()?;
            continue;
        }
        const EVENT_LIMIT: u64 = 8 * 1024 * 1024;
        let metadata = directory.symlink_metadata(name).ok()?;
        if !metadata.is_file() || metadata.len() > EVENT_LIMIT {
            return None;
        }
        let file = directory
            .open_with(
                name,
                OpenOptions::new().read(true).follow(FollowSymlinks::No),
            )
            .ok()?;
        let metadata = file.metadata().ok()?;
        if !metadata.is_file() || metadata.len() > EVENT_LIMIT {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(EVENT_LIMIT + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 > EVENT_LIMIT {
            return None;
        }
        return serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
            .ok();
    }
    None
}

pub(crate) fn trusted_push_event(revision: &str) -> Option<Value> {
    trusted_actions_event(revision, "push", None)
}
