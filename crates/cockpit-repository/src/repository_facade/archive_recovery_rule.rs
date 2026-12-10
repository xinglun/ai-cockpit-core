#[path = "archive_recovery_rule_table.rs"]
mod table;
use table::{select_archive_artifact_action, select_archive_publication};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Presence {
    Missing,
    Exact,
    Different,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Original {
    Generated,
    SameBytes,
    Retained,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Publication {
    Prepared,
    PartialTerminal,
    Committed,
    Hold,
}

pub(super) fn publication(manifest: Presence, receipt: Option<Presence>) -> Publication {
    use Presence::{Exact, Missing};
    select_archive_publication!(manifest, receipt)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ArtifactAction {
    Keep,
    RestoreOriginal,
    RemoveStagedTarget,
    RemoveActiveDuplicate,
    Hold,
}

pub(super) fn artifact_action(
    publication: Publication,
    original: Original,
    active: Presence,
    archived: Presence,
) -> ArtifactAction {
    use ArtifactAction::{Hold, Keep, RemoveActiveDuplicate, RemoveStagedTarget, RestoreOriginal};
    use Original::{Generated, Retained, SameBytes};
    use Presence::{Exact, Missing};

    select_archive_artifact_action!(publication, original, active, archived)
}
