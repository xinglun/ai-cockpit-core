use super::{ObserverError, RepositorySnapshot, repository_id};
use cockpit_git::{GitRepository, ScopePathObservation};
use cockpit_protocol::Contract;
use std::{collections::BTreeSet, path::Path};

const EVIDENCE_UNAVAILABLE: &str = "scope_path_evidence_unavailable";

pub(super) enum ScopeObservation {
    Available(BTreeSet<String>),
    Unavailable(ObserverError),
}

impl ScopeObservation {
    pub(super) fn capture(root: &Path, contract: &Contract, snapshot: &RepositorySnapshot) -> Self {
        match read_scope_paths(root, contract, snapshot) {
            Ok(facts) => Self::Available(
                facts
                    .committed_paths
                    .into_iter()
                    .chain(facts.working_paths)
                    .collect(),
            ),
            Err(error) => Self::Unavailable(error),
        }
    }

    pub(super) fn governance_input(
        self,
        blockers: &mut Vec<String>,
        fallback: impl FnOnce() -> Vec<String>,
    ) -> Vec<String> {
        match self {
            Self::Available(paths) => paths.into_iter().collect(),
            Self::Unavailable(_) => {
                blockers.push(EVIDENCE_UNAVAILABLE.into());
                fallback()
            }
        }
    }

    pub(super) fn blockers(&self, contract: &Contract) -> Vec<String> {
        match self {
            Self::Available(paths) => cockpit_core::observe_scope_blockers(
                &contract.scope,
                &contract.out_of_scope,
                paths.iter().map(String::as_str),
            )
            .map(|blocker| blocker.code().into())
            .collect(),
            Self::Unavailable(_) => vec![EVIDENCE_UNAVAILABLE.into()],
        }
    }

    pub(super) fn require(self, root: &Path, contract: &Contract) -> Result<(), ObserverError> {
        let state = |message: String| ObserverError::State {
            path: root
                .join(".ai/work-items/active")
                .join(format!("{}.contract.json", contract.work_item_id)),
            message,
        };
        match self {
            Self::Available(paths) => {
                for path in paths {
                    if !super::declared_scope_allows_path(
                        &contract.scope,
                        &contract.out_of_scope,
                        &path,
                    ) {
                        return Err(state(format!(
                            "scope_exceeded: {path:?} is not proven inside the Contract scope; restore the unrelated change or obtain an explicit scope amendment"
                        )));
                    }
                }
                Ok(())
            }
            Self::Unavailable(error) => Err(state(format!(
                "{EVIDENCE_UNAVAILABLE}: {error}; preserve the candidate, restore an observable Contract baseline and refresh preflight, or start related work from a separately authorized base"
            ))),
        }
    }
}

pub(super) fn snapshot_matches_canonical_root(
    snapshot: &RepositorySnapshot,
    canonical_root: &Path,
) -> bool {
    [&snapshot.root, &snapshot.git_root]
        .into_iter()
        .all(|candidate| std::fs::canonicalize(candidate).ok().as_deref() == Some(canonical_root))
}

fn read_scope_paths(
    root: &Path,
    contract: &Contract,
    snapshot: &RepositorySnapshot,
) -> Result<ScopePathObservation, ObserverError> {
    let git_error = |message| ObserverError::State {
        path: root.to_owned(),
        message,
    };
    let current_root = std::fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.to_owned(),
        source,
    })?;
    if !snapshot_matches_canonical_root(snapshot, &current_root) {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    if contract.repository_id != repository_id(root).to_string() {
        return Err(git_error(
            "Contract repository identity does not match the observed checkout".into(),
        ));
    }
    let head = snapshot
        .head
        .as_deref()
        .ok_or_else(|| git_error("the observation has no committed HEAD".into()))?;
    let git = GitRepository::discover(root).map_err(|error| git_error(error.to_string()))?;
    if !git.matches_worktree_root(&current_root) {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    git.observe_scope_paths(&contract.base_revision, head)
        .map_err(|error| git_error(error.to_string()))
}

#[cfg(test)]
mod scope_observation_tests {
    use super::ScopeObservation;
    use crate::ObserverError;
    use std::path::PathBuf;

    #[test]
    fn scope_observation_incomplete_never_becomes_pass_and_keeps_visible_local_paths() {
        let unavailable = ScopeObservation::Unavailable(ObserverError::State {
            path: PathBuf::new(),
            message: "candidate baseline could not be proven".into(),
        });
        let mut blockers = Vec::new();
        let paths = unavailable.governance_input(&mut blockers, || vec!["work".into()]);
        assert_eq!(paths, ["work"]);
        assert_eq!(blockers, ["scope_path_evidence_unavailable"]);
    }
}
