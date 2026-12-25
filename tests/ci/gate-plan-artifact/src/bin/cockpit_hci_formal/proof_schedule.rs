use super::{ADDITIONAL_NEGATIVES, PROOF_IMPACT, ProofRegistration, STANDARD_PROOF_PHASES};

pub(super) type RegisteredProof = (&'static str, &'static ProofRegistration);

pub(super) fn all_registered_proofs() -> Vec<RegisteredProof> {
    PROOF_IMPACT
        .iter()
        .map(|(key, proof, _)| (*key, *proof))
        .collect()
}

pub(super) struct RequiredProofPhase<'a> {
    pub(super) name: &'static str,
    pub(super) cfg: Option<&'static str>,
    pub(super) proof: &'a ProofRegistration,
}

impl RequiredProofPhase<'_> {
    #[cfg(test)]
    pub(super) fn is_negative(&self) -> bool {
        self.cfg.is_some()
    }
}

pub(super) fn required_phases(
    proof: &ProofRegistration,
) -> impl Iterator<Item = RequiredProofPhase<'_>> {
    let [positive, negative] = STANDARD_PROOF_PHASES;
    [
        RequiredProofPhase {
            name: "positive",
            cfg: positive,
            proof,
        },
        RequiredProofPhase {
            name: "negative",
            cfg: negative,
            proof,
        },
    ]
    .into_iter()
    .chain(
        ADDITIONAL_NEGATIVES
            .iter()
            .filter(move |(_, _, negative)| proof.path == negative.path)
            .map(|(cfg, name, check)| RequiredProofPhase {
                name,
                cfg: Some(cfg),
                proof: check,
            }),
    )
}

#[cfg(test)]
struct ReleaseTestsDiagnosticPlan {
    proofs: Vec<RegisteredProof>,
}

#[cfg(test)]
impl ReleaseTestsDiagnosticPlan {
    fn full() -> Self {
        Self {
            proofs: all_registered_proofs(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_tests_diagnostic_uses_the_exact_full_registration_without_quality_selection() {
        let expected = || {
            PROOF_IMPACT
                .iter()
                .map(|(key, proof, _)| {
                    (
                        *key,
                        proof.path,
                        proof.positive,
                        proof.negative,
                        proof.assertion,
                    )
                })
                .collect::<Vec<_>>()
        };
        let facts = |entries: Vec<RegisteredProof>| {
            entries
                .into_iter()
                .map(|(key, proof)| {
                    (
                        key,
                        proof.path,
                        proof.positive,
                        proof.negative,
                        proof.assertion,
                    )
                })
                .collect::<Vec<_>>()
        };
        let documentation = vec![String::from("docs/test-only-source.md")];
        let plan = ReleaseTestsDiagnosticPlan::full();
        assert!(!plan.proofs.is_empty());
        assert_eq!(facts(plan.proofs), expected());
        assert_eq!(
            facts(super::super::selected_proofs(
                super::super::Route::Release,
                Some(&documentation)
            )),
            expected()
        );
        assert!(
            super::super::selected_proofs(super::super::Route::Quality, Some(&documentation))
                .is_empty()
        );
        assert_eq!(
            facts(super::super::selected_proofs(
                super::super::Route::Quality,
                None
            )),
            expected()
        );
    }

    #[test]
    fn required_phases_preserve_every_legacy_expected_theorem_cfg_and_assertion_in_order() {
        let mut checked_extras = 0;
        for (_, proof, _) in PROOF_IMPACT {
            let phase_facts = |name, cfg, p: &ProofRegistration| {
                (name, cfg, p.path, p.positive, p.negative, p.assertion)
            };
            let mut expected = vec![
                phase_facts("positive", None, proof),
                phase_facts("negative", Some("cockpit_verus_negative"), proof),
            ];
            for (cfg, name, negative) in ADDITIONAL_NEGATIVES {
                if proof.path == negative.path {
                    checked_extras += 1;
                    expected.push(phase_facts(*name, Some(*cfg), negative));
                }
            }
            let observed = required_phases(proof)
                .map(|phase| {
                    assert_eq!(phase.is_negative(), phase.cfg.is_some());
                    phase_facts(phase.name, phase.cfg, phase.proof)
                })
                .collect::<Vec<_>>();
            assert_eq!(observed, expected, "{}", proof.path);
        }
        assert!(checked_extras > 0);
    }
}
