//! Synthetic observations only. Nothing opens a journal or sends a change.
#[path = "../src/governance/runtime/ordinary_git/readback_rule.rs"]
mod readback_rule;

use cockpit_core::Digest;
use cockpit_git::LocalOrdinaryGitSend;
use readback_rule::{managed_rule_confirmed_readback, retain_confirmed_rule_readback};

#[test]
fn fresh_rule_observation_requires_all_five_identities() {
    let tip = "a".repeat(40);
    let rule = Digest::sha256_bytes(b"rule");
    let endpoint = Digest::sha256_bytes(b"endpoint");
    let repository = Digest::sha256_bytes(b"repository");
    let reference = Digest::sha256_bytes(b"refs/heads/fixture");
    // Only the five comparison operands, independent of the private receipt format.
    let expected = (&tip, &rule, &endpoint, &repository, &reference);
    let original = serde_json::to_vec(&expected).unwrap();
    let other = Digest::sha256_bytes(b"other");
    let other_tip = "b".repeat(40);
    for (field, observation) in [
        ("exact", expected),
        (
            "tip",
            (&other_tip, &rule, &endpoint, &repository, &reference),
        ),
        ("rule", (&tip, &other, &endpoint, &repository, &reference)),
        ("endpoint", (&tip, &rule, &other, &repository, &reference)),
        ("repository", (&tip, &rule, &endpoint, &other, &reference)),
        ("reference", (&tip, &rule, &endpoint, &repository, &other)),
    ] {
        let bytes = serde_json::to_vec(&observation).unwrap();
        let (oid, rules, target, repo, branch): (String, Digest, Digest, Digest, Digest) =
            serde_json::from_slice(&bytes).unwrap();
        let matches = managed_rule_confirmed_readback!(
            oid.as_str(),
            tip.as_str(),
            &rules,
            &rule,
            &target,
            &endpoint,
            repo.as_str(),
            repository.as_str(),
            branch,
            reference,
        );
        assert_eq!(matches, field == "exact", "{field}");
        assert_eq!(
            serde_json::to_vec(&(&oid, &rules, &target, &repo, &branch)).unwrap(),
            bytes
        );
        assert_eq!(serde_json::to_vec(&expected).unwrap(), original);
    }
}

#[test]
fn only_confirmed_observations_consult_retention_once() {
    use LocalOrdinaryGitSend::{Confirmed, Refused, Unconfirmed};

    for (observed, retained, expected, calls) in [
        (Confirmed, true, Confirmed, 1),
        (Confirmed, false, Unconfirmed, 1),
        (Refused, true, Refused, 0),
        (Refused, false, Refused, 0),
        (Unconfirmed, true, Unconfirmed, 0),
        (Unconfirmed, false, Unconfirmed, 0),
    ] {
        let mut probes = 0;
        let result = retain_confirmed_rule_readback!(observed, {
            probes += 1;
            retained
        });
        assert_eq!(result, expected, "{observed:?}, retained={retained}");
        assert_eq!(probes, calls, "{observed:?}, retained={retained}");
    }
}
