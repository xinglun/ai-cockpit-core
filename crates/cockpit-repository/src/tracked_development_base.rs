use super::{ObserverError, RepositorySnapshot, git_text, valid_git_object_id};
use cockpit_protocol::{DevelopmentBaseSelection, RepositoryConfig};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TrackedDevelopmentBase {
    #[serde(skip)]
    pub(super) branch: String,
    pub(super) remote: String,
    pub(super) remote_branch_ref: String,
    pub(super) tracking_ref: String,
    pub(super) revision: String,
}

pub(super) fn project_checkout(root: &Path) -> Result<PathBuf, ObserverError> {
    let primary = super::git_worktree_records(root)?
        .into_iter()
        .next()
        .and_then(|record| record.path)
        .ok_or_else(|| base_error(root, "the primary checkout is unavailable"))?;
    std::fs::canonicalize(&primary).map_err(|source| ObserverError::Read {
        path: primary,
        source,
    })
}

pub(super) fn configured_development_base(
    root: &Path,
) -> Result<Option<TrackedDevelopmentBase>, ObserverError> {
    cockpit_git::with_read_only_observation(|| {
        let primary = project_checkout(root)?;
        let Some(stored) = read_project_config(&primary)? else {
            return Ok(None);
        };
        let config: RepositoryConfig = toml::from_str(&stored).map_err(|error| {
            base_error(
                &primary,
                format!("cannot read the project setting: {error}"),
            )
        })?;
        let Some(selection) = config.development_base else {
            return Ok(None);
        };
        if config.repository_id != super::repository_id(root).to_string() {
            return Err(base_error(
                root,
                "the checkout does not share the attached project identity",
            ));
        }
        resolve_tracked_development_base(root, &selection).map(Some)
    })
}

pub(super) fn read_project_config(root: &Path) -> Result<Option<String>, ObserverError> {
    if !check_project_config_path(root)? {
        return Ok(None);
    }
    let root_dir = cap_std::fs::Dir::open_ambient_dir(root, cap_std::ambient_authority()).map_err(
        |source| ObserverError::Read {
            path: root.into(),
            source,
        },
    )?;
    read_project_config_from_root(root, &root_dir)
}

pub(super) fn check_project_config_path(root: &Path) -> Result<bool, ObserverError> {
    project_config_directory_present(
        root,
        std::fs::symlink_metadata(root.join(".ai")).map(|meta| meta.file_type().is_dir()),
    )
}

pub(super) fn project_config_directory_present(
    root: &Path,
    entry: std::io::Result<bool>,
) -> Result<bool, ObserverError> {
    match entry {
        Ok(true) => Ok(true),
        Ok(false) => Err(base_error(root, ".ai must be a regular directory")),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(ObserverError::Read {
            path: root.join(".ai"),
            source,
        }),
    }
}

pub(super) fn read_project_config_from_root(
    root: &Path,
    directory: &cap_std::fs::Dir,
) -> Result<Option<String>, ObserverError> {
    use super::{
        MAX_VERIFICATION_IDENTITY_FILE_BYTES, open_cap_directory_nofollow_strict,
        read_cap_file_nofollow_bounded,
    };
    let ai_path = root.join(".ai");
    let config_path = ai_path.join("cockpit.toml");
    let ai = open_cap_directory_nofollow_strict(directory, ".ai", &ai_path)?;
    match ai.symlink_metadata("cockpit.toml") {
        Ok(meta) if meta.file_type().is_file() => {}
        Ok(_) => return Err(base_error(root, "cockpit.toml must be a regular file")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(ObserverError::Read {
                path: config_path,
                source,
            });
        }
    }
    let bytes = read_cap_file_nofollow_bounded(
        &ai,
        "cockpit.toml",
        &config_path,
        MAX_VERIFICATION_IDENTITY_FILE_BYTES,
    )?;
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|error| base_error(root, format!("project setting is not UTF-8: {error}")))
}

pub fn development_base_choices(
    root: &Path,
) -> Result<Vec<DevelopmentBaseSelection>, ObserverError> {
    cockpit_git::with_read_only_observation(|| {
        let remotes = observed_remotes(root)?;
        let refs = observed_tracking_refs(root, "refs/remotes/")?;
        let mut choices: Vec<_> = refs
            .lines()
            .filter_map(direct_tracking_commit)
            .filter_map(|(reference, _)| development_target(&remotes, reference))
            .collect();
        choices.sort_by(|left, right| {
            (&left.remote, &left.branch).cmp(&(&right.remote, &right.branch))
        });
        choices.dedup();
        Ok(choices)
    })
}

struct RemoteFetchConfiguration {
    name: String,
    refspecs: String,
}

fn observed_remotes(root: &Path) -> Result<Vec<RemoteFetchConfiguration>, ObserverError> {
    let names = git_text(root, &["remote"])
        .ok_or_else(|| base_error(root, "cannot read configured Git remotes"))?;
    Ok(names
        .lines()
        .filter_map(|name| {
            let key = format!("remote.{name}.fetch");
            git_text(root, &["config", "--get-all", &key]).map(|refspecs| {
                RemoteFetchConfiguration {
                    name: name.into(),
                    refspecs,
                }
            })
        })
        .collect())
}

fn observed_tracking_refs(root: &Path, filter: &str) -> Result<String, ObserverError> {
    git_text(
        root,
        &[
            "for-each-ref",
            "--format=%(refname)%00%(symref)%00%(objectname)%00%(objecttype)",
            filter,
        ],
    )
    .ok_or_else(|| base_error(root, "cannot read remote-tracking refs"))
}

fn direct_tracking_commit(line: &str) -> Option<(&str, &str)> {
    let mut fields = line.split('\0');
    match (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) {
        (Some(reference), Some(""), Some(revision), Some("commit"), None)
            if valid_git_object_id(revision) =>
        {
            Some((reference, revision))
        }
        _ => None,
    }
}

fn refspec_destination_matches(refspec: &str, reference: &str) -> bool {
    let Some((_, destination)) = refspec.split_once(':') else {
        return false;
    };
    if let Some((prefix, suffix)) = destination.split_once('*') {
        reference.len() >= prefix.len() + suffix.len()
            && reference.starts_with(prefix)
            && reference.ends_with(suffix)
    } else {
        destination == reference
    }
}

fn development_target(
    remotes: &[RemoteFetchConfiguration],
    reference: &str,
) -> Option<DevelopmentBaseSelection> {
    let mut candidates = remotes.iter().filter(|remote| {
        remote
            .refspecs
            .lines()
            .any(|spec| refspec_destination_matches(spec, reference))
    });
    let remote = candidates.next()?;
    if candidates.next().is_some() {
        return None;
    }
    let prefix = format!("refs/remotes/{}/", remote.name);
    let branch = reference.strip_prefix(&prefix)?;
    if branch.is_empty() {
        return None;
    }
    for refspec in remote.refspecs.lines() {
        let (source, destination) = refspec
            .strip_prefix('+')
            .unwrap_or(refspec)
            .split_once(':')?;
        let selector = source.strip_prefix("refs/heads/")?;
        if destination.strip_prefix(&prefix) != Some(selector)
            || (selector.contains('*') && selector != "*")
        {
            return None;
        }
    }
    Some(DevelopmentBaseSelection {
        remote: remote.name.clone(),
        branch: branch.into(),
    })
}

pub(super) fn resolve_tracked_development_base(
    root: &Path,
    selection: &DevelopmentBaseSelection,
) -> Result<TrackedDevelopmentBase, ObserverError> {
    cockpit_git::with_read_only_observation(|| {
        let remote = &selection.remote;
        let branch = &selection.branch;
        let remote_branch_ref = format!("refs/heads/{branch}");
        let tracking_ref = format!("refs/remotes/{remote}/{branch}");
        if remote.is_empty()
            || branch.is_empty()
            || git_text(root, &["check-ref-format", &remote_branch_ref]).is_none()
            || git_text(root, &["check-ref-format", &tracking_ref]).is_none()
            || development_target(&observed_remotes(root)?, &tracking_ref).as_ref()
                != Some(selection)
        {
            return Err(base_error(
                root,
                "choose an exact configured remote and an unambiguous same-named tracking branch",
            ));
        }
        let refs = observed_tracking_refs(root, &tracking_ref)?;
        let revision = refs
            .lines()
            .filter_map(direct_tracking_commit)
            .find_map(|(reference, oid)| (reference == tracking_ref).then_some(oid))
            .ok_or_else(|| base_error(root, "the exact remote-tracking commit is unavailable; synchronize the chosen branch first"))?;
        Ok(TrackedDevelopmentBase {
            branch: branch.clone(),
            remote: remote.clone(),
            remote_branch_ref,
            tracking_ref,
            revision: revision.into(),
        })
    })
}

impl TrackedDevelopmentBase {
    pub(super) fn require_current_at_start(
        &self,
        root: &Path,
        snapshot: &RepositorySnapshot,
    ) -> Result<(), ObserverError> {
        if snapshot.head.as_deref() != Some(self.revision.as_str())
            || configured_development_base(root)?.as_ref() != Some(self)
        {
            return Err(base_error(
                root,
                "the selected base or Work Item HEAD changed during start",
            ));
        }
        Ok(())
    }
}

fn base_error(root: &Path, message: impl std::fmt::Display) -> ObserverError {
    ObserverError::State {
        path: root.into(),
        message: format!("configured development branch: {message}"),
    }
}
