macro_rules! select_archive_publication {
    ($manifest:expr, $receipt:expr) => {
        match ($manifest, $receipt) {
            (Missing, None | Some(Missing)) => Publication::Prepared,
            (Exact, Some(Missing)) => Publication::PartialTerminal,
            (Exact, None | Some(Exact)) => Publication::Committed,
            _ => Publication::Hold,
        }
    };
}

macro_rules! select_archive_artifact_action {
    ($publication:expr, $original:expr, $active:expr, $archived:expr) => {
        match ($publication, $original, $active, $archived) {
            (Publication::Prepared | Publication::PartialTerminal, Generated, Missing, Missing)
            | (
                Publication::Prepared | Publication::PartialTerminal,
                SameBytes | Retained,
                Exact,
                Missing,
            )
            | (Publication::Committed, _, Missing, Exact) => Keep,
            (Publication::Prepared | Publication::PartialTerminal, Generated, Missing, Exact)
            | (
                Publication::Prepared | Publication::PartialTerminal,
                SameBytes | Retained,
                Exact,
                Exact,
            ) => RemoveStagedTarget,
            (Publication::Prepared | Publication::PartialTerminal, SameBytes, Missing, Exact) => {
                RestoreOriginal
            }
            (Publication::Committed, SameBytes | Retained, Exact, Exact) => RemoveActiveDuplicate,
            _ => Hold,
        }
    };
}

pub(super) use {select_archive_artifact_action, select_archive_publication};
