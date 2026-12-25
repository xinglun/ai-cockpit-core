use vstd::prelude::*;

#[path = "../../src/repository_facade/repository_attachment/repeat_attachment_rule.rs"]
mod rule;
use rule::primary_attachment_config_requires_publication;

verus! {
    proof fn primary_replay_never_publishes_existing_config(preserves_existing: bool)
        ensures primary_attachment_config_requires_publication!(preserves_existing) <==> !preserves_existing,
    {}

    #[cfg(cockpit_verus_negative)]
    proof fn primary_replay_can_overwrite_existing_config() {
        let published = primary_attachment_config_requires_publication!(true);
        assert(published);
    }
}
