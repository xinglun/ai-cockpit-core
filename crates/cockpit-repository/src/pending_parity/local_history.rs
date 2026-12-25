use super::{Entry, HostedPendingReview, REGISTRY, binding::full_revision};
use cockpit_git::{GitRepository, observation_command, with_read_only_observation};
use std::{
    collections::HashSet,
    io::{BufRead, BufReader},
    path::Path,
    process::Stdio,
};

pub(super) struct Checkout {
    branch: String,
    head: String,
    append: Option<VerifiedAppend>,
}

struct VerifiedAppend {
    parent: String,
    ancestors: HashSet<String>,
}

pub struct Append {
    head: String,
    pub parent: Option<String>,
}

impl Checkout {
    pub(super) fn observe(
        repo: &Path,
        registry: &[u8],
        reviewed_heads: &HashSet<String>,
    ) -> Result<Self, String> {
        with_read_only_observation(|| {
            let repository = GitRepository::discover(repo).map_err(|error| error.to_string())?;
            if !repository.matches_worktree_root(repo) {
                return Err("expected the Git worktree root".into());
            }
            let reference =
                symbolic_ref(repo, "HEAD")?.ok_or("expected a local feature or default branch")?;
            let branch = reference
                .strip_prefix("refs/heads/")
                .filter(|branch| !branch.is_empty())
                .ok_or("expected a local branch ref")?
                .to_owned();
            let append = Append::observe(repo)?;
            let proof = append.prove(repo, registry, reviewed_heads).ok();
            let head = git(repo, &["rev-parse", "--verify", "HEAD^{commit}"])?;
            if std::str::from_utf8(&head)
                .map_err(|error| error.to_string())?
                .trim_end()
                != append.head
                || symbolic_ref(repo, "HEAD")?.as_deref() != Some(reference.as_str())
            {
                return Err("checkout changed during pending parity observation".into());
            }
            Ok(Self {
                branch,
                head: append.head,
                append: proof,
            })
        })
    }

    pub(super) fn is_default(&self, branch: &str) -> bool {
        !branch.is_empty() && self.branch == branch
    }

    pub(super) fn proves_registration(&self, entry: &Entry) -> bool {
        let Some(append) = &self.append else {
            return false;
        };
        entry.registry_base_revision.as_str() == Some(append.parent.as_str())
            && entry
                .head_revision
                .as_str()
                .is_some_and(|head| full_revision(head) && append.ancestors.contains(head))
    }
    pub(super) fn proves_ordinary_finalizations<'a>(
        &self,
        repo: &Path,
        review: &str,
        base_branch: &str,
        remote: &str,
        ids: impl Iterator<Item = &'a str>,
    ) -> bool {
        with_read_only_observation(|| {
            let reference = format!("refs/remotes/{remote}/HEAD");
            let prefix = format!("refs/remotes/{remote}/");
            let Ok(default) = symbolic_ref(repo, &reference) else {
                return false;
            };
            if default
                .as_deref()
                .is_some_and(|reference| reference.strip_prefix(&prefix) != Some(base_branch))
                || !full_revision(review)
                || self.is_default(base_branch)
            {
                return false;
            }
            let Ok(changes) = git(
                repo,
                &[
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--no-renames",
                    "--name-status",
                    "-z",
                    review,
                    &self.head,
                    "--",
                ],
            ) else {
                return false;
            };
            ids.into_iter()
                .all(|id| allowed_finalization_drift(&changes, id))
        })
    }
}

pub(super) fn proves_hosted_finalization_head(
    repo: &Path,
    review: &HostedPendingReview,
    remote: &str,
    recorded_head: &str,
) -> bool {
    let reference = format!("refs/remotes/{remote}/HEAD");
    let default_branch = format!("refs/remotes/{remote}/{}", review.base_branch);
    if !matches!(symbolic_ref(repo, &reference), Ok(default) if default.as_deref().is_none_or(|branch| branch == default_branch))
        || !full_revision(recorded_head)
    {
        return false;
    }
    if recorded_head == review.source {
        return true;
    }
    let Ok(repository) = GitRepository::discover(repo) else {
        return false;
    };
    repository.matches_worktree_root(repo)
        && repository
            .is_ancestor_bounded(recorded_head, &review.source, 4096)
            .unwrap_or(false)
        && git(
            repo,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--name-status",
                "-z",
                recorded_head,
                &review.source,
                "--",
            ],
        )
        .is_ok_and(|changes| allowed_finalization_drift(&changes, &review.work_item_id))
}

pub(super) fn proves_local_finalization_checkout(
    repo: &Path,
    id: &str,
    context: &cockpit_protocol::ResourceFinalizationContext,
    reviewed: &str,
    base: &str,
) -> bool {
    with_read_only_observation(|| {
        local_reviewed_checkout(repo, id, context, Some(reviewed), base).unwrap_or(false)
    })
}

pub(super) fn proves_local_unfinalized_checkout(
    repo: &Path,
    id: &str,
    context: &cockpit_protocol::ResourceFinalizationContext,
    base: &str,
) -> bool {
    with_read_only_observation(|| {
        local_reviewed_checkout(repo, id, context, None, base).unwrap_or(false)
    })
}

fn local_reviewed_checkout(
    repo: &Path,
    id: &str,
    context: &cockpit_protocol::ResourceFinalizationContext,
    finalized_head: Option<&str>,
    base: &str,
) -> Option<bool> {
    let repository = GitRepository::discover(repo).ok()?;
    if !repository.matches_worktree_root(repo)
        || finalized_head.is_some_and(|head| !full_revision(head))
        || !full_revision(base)
    {
        return None;
    }
    repository
        .require_observation_without_project_helpers()
        .ok()?;
    let remote = &context.base_remote;
    let default = format!("refs/remotes/{remote}/{}", context.base_branch);
    if symbolic_ref(repo, &format!("refs/remotes/{remote}/HEAD")).ok()?? != default {
        return None;
    }
    let feature = format!("refs/heads/{}", context.branch);
    let resolve = |reference: &str| {
        let expression = format!("{reference}^{{commit}}");
        let output = git(
            repo,
            &["rev-parse", "--verify", "--end-of-options", &expression],
        )
        .ok()?;
        let value = std::str::from_utf8(&output).ok()?.strip_suffix('\n')?;
        full_revision(value).then(|| value.to_owned())
    };
    let head = resolve("HEAD")?;
    let default_revision = resolve(&default)?;
    let branch = symbolic_ref(repo, "HEAD").ok()?;
    let source = resolve(&feature)?;
    let reviewed = finalized_head.unwrap_or(source.as_str());
    if finalized_head.is_none()
        && repository
            .is_ancestor_bounded(&source, &default_revision, 4096)
            .ok()?
    {
        return None;
    }
    if feature == format!("refs/heads/{}", context.base_branch) {
        return None;
    }
    match branch.as_deref() {
        Some(branch) if branch == feature && head == source => {}
        None if head == source => {}
        None => {
            let parents = git(repo, &["rev-list", "--parents", "-n", "1", &head]).ok()?;
            let parents: Vec<_> = std::str::from_utf8(&parents)
                .ok()?
                .split_whitespace()
                .collect();
            if parents.as_slice() != [head.as_str(), default_revision.as_str(), source.as_str()] {
                return None;
            }
        }
        _ => return None,
    }
    if !repository
        .is_ancestor_bounded(base, &default_revision, 4096)
        .ok()?
        || !repository.is_ancestor_bounded(base, reviewed, 4096).ok()?
        || !repository
            .is_ancestor_bounded(reviewed, &source, 4096)
            .ok()?
        || !git(
            repo,
            &[
                "-c",
                "core.fsmonitor=false",
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
            ],
        )
        .ok()?
        .is_empty()
    {
        return None;
    }
    let changes = |from: &str, to: &str| {
        git(
            repo,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--name-status",
                "-z",
                from,
                to,
                "--",
            ],
        )
        .ok()
    };
    let mut governance = vec![
        ".ai/project.json".to_owned(),
        format!(".ai/work-items/archive/{id}.contract.json"),
        format!(".ai/work-items/archive/{id}.archive.json"),
        format!(".ai/work-items/archive/{id}.summary.json"),
        format!(".ai/work-items/archive/{id}.outcome.json"),
        format!(".ai/evidence/{id}.verification.json"),
    ];
    if finalized_head.is_some() {
        governance.push(format!(".ai/decisions/{id}.finalize.json"));
    } else {
        let context_record = format!(".ai/decisions/{id}.resource-context.json");
        if repo.join(&context_record).is_file() {
            governance.push(context_record);
        }
    }
    let mut tracked = vec!["ls-files", "--error-unmatch", "--"];
    tracked.extend(governance.iter().map(String::as_str));
    git(repo, &tracked).ok()?;
    if finalized_head.is_none() {
        let mut indexed = vec!["ls-files", "-v", "-z", "--"];
        indexed.extend(governance.iter().map(String::as_str));
        let entries = git(repo, &indexed).ok()?;
        if !entries
            .split(|byte| *byte == 0)
            .all(|entry| entry.is_empty() || entry.starts_with(b"H "))
            || !governance.iter().all(|path| {
                crate::legacy_closeout_source::committed_record_matches(
                    &repository,
                    &source,
                    path,
                    true,
                ) == Some(true)
            })
            || !["close", "finalize", "finalize-recovery", "resource-context"]
                .into_iter()
                .all(|kind| {
                    let path = format!(".ai/decisions/{id}.{kind}.json");
                    crate::legacy_closeout_source::committed_record_matches(
                        &repository,
                        &source,
                        &path,
                        false,
                    ) == Some(true)
                })
        {
            return None;
        }
    }
    let source_changes = changes(reviewed, &source)?;
    let source_matches = if source == head {
        true
    } else {
        let mut arguments = vec![
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--name-only",
            "-z",
            source.as_str(),
            head.as_str(),
            "--",
        ];
        arguments.extend(governance.iter().map(String::as_str));
        git(repo, &arguments).ok()?.is_empty()
    };
    Some(
        source_matches
            && allowed_finalization_drift(&source_changes, id)
            && resolve("HEAD").as_ref() == Some(&head)
            && resolve(&feature).as_ref() == Some(&source)
            && resolve(&default).as_ref() == Some(&default_revision)
            && symbolic_ref(repo, &format!("refs/remotes/{remote}/HEAD"))
                .ok()?
                .as_deref()
                == Some(default.as_str())
            && symbolic_ref(repo, "HEAD").ok()? == branch,
    )
}

pub(super) fn resolve_observed_commit(repo: &Path, revision: &str) -> Option<String> {
    if !matches!(revision.len(), 7 | 40)
        || !revision
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    with_read_only_observation(|| {
        let repository = GitRepository::discover(repo).ok()?;
        if !repository.matches_worktree_root(repo) {
            return None;
        }
        repository
            .require_observation_without_project_helpers()
            .ok()?;
        let output = git(repo, &["rev-parse", &format!("--disambiguate={revision}")]).ok()?;
        let object = unique_object_id(&output, revision)?;
        let kind = git(repo, &["cat-file", "-t", object]).ok()?;
        (kind == b"commit\n").then(|| object.to_owned())
    })
}

fn unique_object_id<'a>(output: &'a [u8], prefix: &str) -> Option<&'a str> {
    let mut objects = std::str::from_utf8(output).ok()?.lines();
    let object = objects.next()?;
    (objects.next().is_none() && full_revision(object) && object.starts_with(prefix))
        .then_some(object)
}

fn allowed_finalization_drift(changes: &[u8], id: &str) -> bool {
    let Ok(text) = std::str::from_utf8(changes) else {
        return false;
    };
    if !text.is_empty() && !text.ends_with('\0') {
        return false;
    }
    let mut fields = text.split_terminator('\0');
    while let Some(kind) = fields.next() {
        let Some(path) = fields.next() else {
            return false;
        };
        if path == REGISTRY {
            if !matches!(kind, "A" | "M") {
                return false;
            }
            continue;
        }
        let canonical = format!(".ai/decisions/{id}.finalize.json");
        let transition = path
            .strip_prefix(&format!(".ai/decisions/{id}.finalize."))
            .and_then(|name| name.strip_suffix(".json"))
            .is_some_and(|digest| cockpit_core::lower_hex::has_width(digest, &[64]));
        if kind != "A"
            || !(path == canonical
                || transition
                || [
                    format!(".ai/evidence/{id}/quality-route-post-finalize.json"),
                    format!(".ai/evidence/{id}/repository-gates-post-finalize.json"),
                    format!(".ai/decisions/{id}.close.json"),
                ]
                .iter()
                .any(|allowed| path == allowed.as_str()))
        {
            return false;
        }
    }
    true
}

impl Append {
    pub fn observe(repo: &Path) -> Result<Self, String> {
        Self::from_revision(repo, "HEAD")
    }

    pub(super) fn at_revision(repo: &Path, revision: &str) -> Result<Self, String> {
        if !full_revision(revision) {
            return Err("registry append requires a complete Git revision".into());
        }
        let append = Self::from_revision(repo, revision)?;
        if append.head != revision {
            return Err("registry append does not match its source revision".into());
        }
        Ok(append)
    }

    fn from_revision(repo: &Path, revision: &str) -> Result<Self, String> {
        let output = git(repo, &["rev-list", "--parents", "-n", "1", revision])?;
        let fields = std::str::from_utf8(&output)
            .map_err(|error| error.to_string())?
            .split_whitespace()
            .collect::<Vec<_>>();
        if !fields.iter().all(|field| full_revision(field)) {
            return Err("registry append has a malformed revision".into());
        }
        let Some(head) = fields.first() else {
            return Err("cannot observe the registry append commit".into());
        };
        let parent = match fields.as_slice() {
            [_, parent] => Some((*parent).to_owned()),
            _ => None,
        };
        Ok(Self {
            head: (*head).to_owned(),
            parent,
        })
    }

    pub(super) fn proves_hosted_registration(
        &self,
        repo: &Path,
        registry: &[u8],
        entry: &Entry,
    ) -> bool {
        let Some(review) = entry
            .head_revision
            .as_str()
            .filter(|revision| full_revision(revision))
        else {
            return false;
        };
        let Some(parent) = self.parent.as_deref() else {
            return false;
        };
        if entry.registry_base_revision.as_str() != Some(parent)
            || !self
                .prove(repo, registry, &HashSet::from([review.to_owned()]))
                .is_ok_and(|append| append.ancestors.contains(review))
        {
            return false;
        }
        git(
            repo,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--name-status",
                "-z",
                review,
                &self.head,
                "--",
            ],
        )
        .is_ok_and(|changes| allowed_finalization_drift(&changes, &entry.work_item_id))
    }

    pub fn changes_only_registry(&self, repo: &Path) -> Result<bool, String> {
        let parent = self
            .parent
            .as_deref()
            .ok_or("registry append must have exactly one parent")?;
        let changes = git(
            repo,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--name-status",
                "-z",
                parent,
                &self.head,
                "--",
            ],
        )?;
        Ok(changes == format!("A\0{REGISTRY}\0").as_bytes()
            || changes == format!("M\0{REGISTRY}\0").as_bytes())
    }

    pub fn matches_registry(&self, repo: &Path, registry: &[u8]) -> Result<bool, String> {
        let blob = format!("{}:{REGISTRY}", self.head);
        let bytes = git(repo, &["show", &blob])?;
        Ok(bytes.as_slice() == registry)
    }

    fn prove(
        &self,
        repo: &Path,
        registry: &[u8],
        reviewed_heads: &HashSet<String>,
    ) -> Result<VerifiedAppend, String> {
        let parent = self
            .parent
            .as_ref()
            .ok_or("registry append must have exactly one parent")?;
        if !self.changes_only_registry(repo)? || !self.matches_registry(repo, registry)? {
            return Err("registry append does not match the committed registry-only change".into());
        }
        let ancestors = reviewed_ancestors(repo, parent, reviewed_heads)?;
        Ok(VerifiedAppend {
            parent: parent.clone(),
            ancestors,
        })
    }
}

fn reviewed_ancestor_lines(
    reader: impl BufRead,
    parent: &str,
    reviewed_heads: &HashSet<String>,
) -> Result<HashSet<String>, String> {
    let mut ancestors = HashSet::new();
    let mut seen_parent = false;
    for revision in reader.lines() {
        let revision = revision.map_err(|error| error.to_string())?;
        if !full_revision(&revision) {
            return Err("malformed pending parity ancestry result".into());
        }
        seen_parent |= revision == parent;
        if reviewed_heads.contains(&revision) {
            ancestors.insert(revision);
        }
    }
    if !seen_parent {
        return Err("registry parent is missing from its ancestry result".into());
    }
    Ok(ancestors)
}

fn reviewed_ancestors(
    repo: &Path,
    parent: &str,
    reviewed_heads: &HashSet<String>,
) -> Result<HashSet<String>, String> {
    let mut command = observation_command();
    command
        .current_dir(repo)
        .args(["--no-replace-objects", "rev-list", parent]);
    if cockpit_git::inherited_observation_deadline().is_some() {
        let output = cockpit_git::observation_output(command)
            .map_err(|error| format!("start Git ancestry: {error}"))?;
        if !output.success {
            return Err(format!(
                "Git ancestry observation failed: {:?}",
                output.exit_code()
            ));
        }
        return reviewed_ancestor_lines(
            std::io::Cursor::new(output.stdout),
            parent,
            reviewed_heads,
        );
    }
    let mut walk = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("start Git ancestry: {error}"))?;
    let observed = (|| {
        let output = walk.stdout.take().ok_or("missing Git ancestry output")?;
        reviewed_ancestor_lines(BufReader::new(output), parent, reviewed_heads)
    })();
    let status = walk.wait().map_err(|error| error.to_string())?;
    if !status.success() {
        return Err(format!("Git ancestry observation failed: {status}"));
    }
    observed
}

pub fn symbolic_ref(repo: &Path, reference: &str) -> Result<Option<String>, String> {
    let mut command = observation_command();
    command
        .current_dir(repo)
        .args(["symbolic-ref", "--quiet", reference]);
    let output = cockpit_git::observation_output(command)
        .map_err(|error| format!("read Git symbolic ref: {error}"))?;
    match output.exit_code() {
        Some(0) => String::from_utf8(output.stdout)
            .map(|reference| Some(reference.trim_end().to_owned()))
            .map_err(|error| error.to_string()),
        Some(1) => Ok(None),
        _ => Err(format!(
            "read Git symbolic ref {reference}: {}",
            String::from_utf8_lossy(&output.stderr)
        )),
    }
}

fn git(repo: &Path, arguments: &[&str]) -> Result<Vec<u8>, String> {
    let mut command = observation_command();
    command
        .current_dir(repo)
        .arg("--no-replace-objects")
        .args(arguments);
    let output = cockpit_git::observation_output(command)
        .map_err(|error| format!("start Git {}: {error}", arguments[0]))?;
    if !output.success {
        return Err(format!(
            "Git {}: {}",
            arguments[0],
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(output.stdout)
}

#[cfg(test)]
mod observed_commit_tests {
    use super::unique_object_id;

    #[test]
    fn abbreviated_observation_requires_exactly_one_matching_object() {
        let first = "123abcd000000000000000000000000000000000";
        let second = "123abcd100000000000000000000000000000000";
        assert_eq!(
            unique_object_id(format!("{first}\n").as_bytes(), "123abcd"),
            Some(first)
        );
        assert!(unique_object_id(format!("{first}\n{second}\n").as_bytes(), "123abcd").is_none());
        assert!(unique_object_id(format!("{first}\n").as_bytes(), "765abcd").is_none());
        assert!(unique_object_id(b"", "123abcd").is_none());
    }
}

#[cfg(test)]
mod scoped_pending_parity_observation_tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn fixture() -> tempfile::TempDir {
        let repository = tempfile::tempdir().unwrap();
        for args in [
            vec!["init", "-q"],
            vec![
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                "fixture",
            ],
        ] {
            let status = std::process::Command::new("git")
                .args(args)
                .current_dir(repository.path())
                .status()
                .unwrap();
            assert!(status.success());
        }
        repository
    }

    #[test]
    fn expired_pending_parity_observation_cannot_read_git_or_walk_ancestry() {
        let repository = fixture();
        let root = repository.path();
        let head = String::from_utf8(git(root, &["rev-parse", "HEAD"]).unwrap())
            .unwrap()
            .trim()
            .to_owned();
        let reviewed_heads = HashSet::from([head.clone()]);
        assert_eq!(
            reviewed_ancestors(root, &head, &reviewed_heads).unwrap(),
            reviewed_heads
        );
        let symbolic = symbolic_ref(root, "HEAD").unwrap();
        assert!(symbolic.is_some());
        cockpit_git::with_observation_deadline(Instant::now() + Duration::from_secs(5), || {
            assert_eq!(
                String::from_utf8(git(root, &["rev-parse", "HEAD"]).unwrap())
                    .unwrap()
                    .trim(),
                head
            );
            assert_eq!(symbolic_ref(root, "HEAD").unwrap(), symbolic);
            assert_eq!(
                reviewed_ancestors(root, &head, &reviewed_heads).unwrap(),
                reviewed_heads
            );
        });

        cockpit_git::with_observation_deadline(Instant::now(), || {
            assert_eq!(
                (
                    git(root, &["rev-parse", "HEAD"]).is_err(),
                    symbolic_ref(root, "HEAD").is_err(),
                    reviewed_ancestors(root, &head, &reviewed_heads).is_err()
                ),
                (true, true, true)
            );
        });
    }

    #[test]
    fn live_scoped_detached_head_is_still_an_observed_absent_symbolic_ref() {
        let repository = fixture();
        let root = repository.path();
        let status = std::process::Command::new("git")
            .args(["checkout", "--quiet", "--detach", "HEAD"])
            .current_dir(root)
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(symbolic_ref(root, "HEAD").unwrap(), None);
        cockpit_git::with_observation_deadline(Instant::now() + Duration::from_secs(5), || {
            assert_eq!(symbolic_ref(root, "HEAD").unwrap(), None);
        });
    }
}
