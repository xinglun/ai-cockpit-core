use vstd::prelude::*;

#[path = "../../src/repository_facade/archive_recovery_rule_table.rs"]
mod table;

use table::{select_archive_artifact_action, select_archive_publication};

verus! {
    enum Presence {
        Missing,
        Exact,
        Different,
    }

    enum Original {
        Generated,
        SameBytes,
        Retained,
    }

    enum Publication {
        Prepared,
        PartialTerminal,
        Committed,
        Hold,
    }

    enum ArtifactAction {
        Keep,
        RestoreOriginal,
        RemoveStagedTarget,
        RemoveActiveDuplicate,
        Hold,
    }

    fn publication(manifest: Presence, receipt: Option<Presence>) -> (result: Publication)
        ensures
            (result is Committed) <==> (manifest is Exact && (receipt is None || receipt == Some(Presence::Exact))),
            (result is PartialTerminal) <==> (manifest is Exact && receipt == Some(Presence::Missing)),
            (manifest is Different || receipt == Some(Presence::Different)) ==> result is Hold,
            (manifest is Missing && receipt == Some(Presence::Exact)) ==> result is Hold,
            (result is Prepared) <==> (manifest is Missing && (receipt is None || receipt == Some(Presence::Missing))),
            (result is Hold) <==> (manifest is Different || receipt == Some(Presence::Different)
                || (manifest is Missing && receipt == Some(Presence::Exact))),
    {
        use Presence::{Exact, Missing};
        select_archive_publication!(manifest, receipt)
    }

    fn action(
        publication: Publication,
        original: Original,
        active: Presence,
        archived: Presence,
    ) -> (result: ArtifactAction)
        ensures
            (publication is Hold || active is Different || archived is Different) ==> result is Hold,
            (result is RemoveActiveDuplicate) ==>
                (publication is Committed && !(original is Generated) && active is Exact && archived is Exact),
            (result is RemoveStagedTarget) ==> !(publication is Committed),
            (publication is Committed && active is Missing && archived is Exact) ==> result is Keep,
            (!(publication is Committed) && original is Retained && !(active is Exact)) ==> result is Hold,
            (result is RestoreOriginal) ==> (original is SameBytes && archived is Exact && active is Missing),
            ((publication is Prepared || publication is PartialTerminal)
                && original is Retained && active is Exact && archived is Exact) ==> result is RemoveStagedTarget,
            ((publication is Prepared || publication is PartialTerminal)
                && original is Retained && active is Exact && archived is Missing) ==> result is Keep,
            (publication is Committed && original is Retained && active is Exact && archived is Exact)
                ==> result is RemoveActiveDuplicate,
            (result is Keep) <==> (
                ((publication is Prepared || publication is PartialTerminal)
                    && original is Generated && active is Missing && archived is Missing)
                || ((publication is Prepared || publication is PartialTerminal)
                    && (original is SameBytes || original is Retained) && active is Exact && archived is Missing)
                || (publication is Committed && active is Missing && archived is Exact)
            ),
            (result is RestoreOriginal) <==> (
                (publication is Prepared || publication is PartialTerminal)
                    && original is SameBytes && active is Missing && archived is Exact
            ),
            (result is RemoveStagedTarget) <==> (
                (publication is Prepared || publication is PartialTerminal)
                    && ((original is Generated && active is Missing && archived is Exact)
                        || ((original is SameBytes || original is Retained) && active is Exact && archived is Exact))
            ),
            (result is RemoveActiveDuplicate) <==> (
                publication is Committed && (original is SameBytes || original is Retained)
                    && active is Exact && archived is Exact
            ),
    {
        use ArtifactAction::{Hold, Keep, RemoveActiveDuplicate, RemoveStagedTarget, RestoreOriginal};
        use Original::{Generated, Retained, SameBytes};
        use Presence::{Exact, Missing};
        select_archive_artifact_action!(publication, original, active, archived)
    }

    #[cfg(cockpit_verus_negative)]
    fn committed_duplicate_cleanup_can_rollback_archive() {
        let selected = action(Publication::Committed, Original::Retained, Presence::Exact, Presence::Exact);
        proof {
            assert(selected is RemoveStagedTarget);
        }
    }
}

fn main() {}
