use super::governance_rule_change::RuleAuthorityVersion;
use crate::Digest;

mod rule;
use rule::{protected_host_write_exact_inputs, protected_host_write_matches};

#[derive(Clone, Copy)]
pub struct ProtectedHostWriteFacts<'a> {
    pub endpoint: &'a Digest,
    pub authority: &'a RuleAuthorityVersion,
    pub previous_rule: Option<&'a Digest>,
}

#[derive(Clone, Copy)]
pub struct ProtectedHostActorFacts<'a> {
    pub current_actor: &'a Digest,
    pub provisioned_executor: &'a Digest,
    pub ordinary_actor: &'a Digest,
}

pub fn compare_at_protected_host_update(
    expected: ProtectedHostWriteFacts<'_>,
    locked: ProtectedHostWriteFacts<'_>,
    principals: ProtectedHostActorFacts<'_>,
) -> bool {
    let canonical = |value: &Digest| value.as_str().parse::<Digest>().is_ok();
    protected_host_write_exact_inputs!(
        canonical(principals.provisioned_executor),
        canonical(principals.ordinary_actor),
        principals.current_actor,
        principals.provisioned_executor,
        principals.ordinary_actor,
        canonical(expected.endpoint),
        expected.endpoint,
        locked.endpoint,
        expected.authority.epoch,
        locked.authority.epoch,
        canonical(&expected.authority.snapshot),
        &expected.authority.snapshot,
        &locked.authority.snapshot,
        expected.previous_rule.is_none_or(canonical),
        expected.previous_rule,
        locked.previous_rule
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_write_requires_each_current_exact_binding_and_principal() {
        let executor = Digest::sha256_bytes(b"executor");
        let ordinary = Digest::sha256_bytes(b"ordinary");
        let endpoint = Digest::sha256_bytes(b"endpoint");
        let snapshot = Digest::sha256_bytes(b"snapshot");
        let prior = Digest::sha256_bytes(b"prior");
        let other = Digest::sha256_bytes(b"other");
        let invalid: Digest = serde_json::from_str("\"invalid\"").unwrap();
        let authority = RuleAuthorityVersion {
            epoch: 1,
            snapshot: snapshot.clone(),
        };
        let wrong_epoch = RuleAuthorityVersion {
            epoch: 2,
            snapshot: snapshot.clone(),
        };
        let zero_epoch = RuleAuthorityVersion {
            epoch: 0,
            snapshot: snapshot.clone(),
        };
        let wrong_snapshot = RuleAuthorityVersion {
            epoch: 1,
            snapshot: other.clone(),
        };
        let malformed_authority = RuleAuthorityVersion {
            epoch: 1,
            snapshot: invalid.clone(),
        };
        let actors = ProtectedHostActorFacts {
            current_actor: &executor,
            provisioned_executor: &executor,
            ordinary_actor: &ordinary,
        };
        let expected = ProtectedHostWriteFacts {
            endpoint: &endpoint,
            authority: &authority,
            previous_rule: Some(&prior),
        };
        assert!(compare_at_protected_host_update(expected, expected, actors));
        assert!(compare_at_protected_host_update(
            ProtectedHostWriteFacts {
                previous_rule: None,
                ..expected
            },
            ProtectedHostWriteFacts {
                previous_rule: None,
                ..expected
            },
            actors,
        ));
        for locked in [
            ProtectedHostWriteFacts {
                endpoint: &other,
                ..expected
            },
            ProtectedHostWriteFacts {
                authority: &wrong_epoch,
                ..expected
            },
            ProtectedHostWriteFacts {
                authority: &wrong_snapshot,
                ..expected
            },
            ProtectedHostWriteFacts {
                previous_rule: Some(&other),
                ..expected
            },
            ProtectedHostWriteFacts {
                previous_rule: None,
                ..expected
            },
        ] {
            assert!(!compare_at_protected_host_update(expected, locked, actors));
        }
        for invalid_expected in [
            ProtectedHostWriteFacts {
                endpoint: &invalid,
                ..expected
            },
            ProtectedHostWriteFacts {
                authority: &zero_epoch,
                ..expected
            },
            ProtectedHostWriteFacts {
                authority: &malformed_authority,
                ..expected
            },
            ProtectedHostWriteFacts {
                previous_rule: Some(&invalid),
                ..expected
            },
        ] {
            assert!(!compare_at_protected_host_update(
                invalid_expected,
                invalid_expected,
                actors
            ));
        }
        for actor_facts in [
            ProtectedHostActorFacts {
                current_actor: &ordinary,
                ..actors
            },
            ProtectedHostActorFacts {
                ordinary_actor: &executor,
                ..actors
            },
            ProtectedHostActorFacts {
                current_actor: &invalid,
                provisioned_executor: &invalid,
                ..actors
            },
            ProtectedHostActorFacts {
                ordinary_actor: &invalid,
                ..actors
            },
        ] {
            assert!(!compare_at_protected_host_update(
                expected,
                expected,
                actor_facts
            ));
        }
    }
}
