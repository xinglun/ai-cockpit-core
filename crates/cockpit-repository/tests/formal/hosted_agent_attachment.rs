use vstd::prelude::*;

#[path = "../../src/repository_facade/repository_attachment/hosted_attachment_rule.rs"]
mod rule;
use rule::hosted_attachment_matches;

verus! {
    fn only_a_matching_observed_attachment_enables_agent_mount(
        attached: Option<u64>,
        expected: u64,
    ) -> (mount: Option<u64>)
        ensures
            mount.is_some() <==> attached == Some(expected),
            mount.is_some() ==> mount == attached,
    {
        hosted_attachment_matches!(attached, observed, observed == expected)
    }

    #[cfg(cockpit_verus_negative)]
    fn a_path_or_config_label_alone_cannot_enable_a_hosted_agent_mount() {
        let mount = only_a_matching_observed_attachment_enables_agent_mount(None, 7);
        proof { assert(mount.is_some()); }
    }
}

fn main() {}
