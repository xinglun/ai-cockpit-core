use cockpit_core::{Digest, governance::governance_rule_change::RuleAuthorityVersion};
use cockpit_repository::rule_supervisor_peer::{
    PeerAdmission, RulePeerAction, RulePeerChallenge, VerifiedRulePeerProof,
    duplex::{
        CoupledRuleSupervisor, OneShotRuleDenial, OneShotRuleOutcome, RuleCommand,
        exchange_rule_command,
    },
    peer_challenge_message,
};
use cockpit_repository::{
    governance::rule_publication::{
        AttemptClaim, AttemptObservation, CommitResult, RulePrecommitObservation,
        RulePublicationPort, RulePublicationRequest,
        supervisor_entry::{
            AuthenticatedRuleSupervisorSession, RuleRevocationOutcome,
            RuleSupervisorRevocationPort, VerifiedOriginalRulePublication,
            VerifiedRulePublicationReview, VerifiedRuleRevocation,
        },
    },
    rule_supervisor_transport::{VerifiedRuleSupervisorConnection, serve_rule_supervisor_once},
};
use ed25519_dalek::{Signer, SigningKey};
use std::{cell::Cell, io, time::Duration};

fn digest(s: &str) -> Digest {
    Digest::sha256_bytes(s.as_bytes())
}

struct CoupledFixture<'a> {
    proof: Option<VerifiedRulePeerProof>,
    sends: &'a Cell<usize>,
    reply: Option<&'a str>,
}

impl CoupledRuleSupervisor for CoupledFixture<'_> {
    fn peer_proof(&self) -> Option<&VerifiedRulePeerProof> {
        self.proof.as_ref()
    }

    fn exchange_once(self, frame: &[u8], maximum_reply: usize, _: Duration) -> io::Result<Vec<u8>> {
        self.sends.set(self.sends.get() + 1);
        let body = &frame[4..];
        assert_eq!(
            u32::from_be_bytes(frame[..4].try_into().unwrap()) as usize,
            body.len()
        );
        assert_eq!(&body[..71], digest("fresh").as_str().as_bytes());
        let value: serde_json::Value = serde_json::from_slice(&body[71..]).unwrap();
        assert_eq!(value["action"], "revoke");
        assert_eq!(value["expected_epoch"], 2);
        let reply = self
            .reply
            .ok_or(io::Error::from(io::ErrorKind::UnexpectedEof))?
            .as_bytes();
        assert!(reply.len() + 4 <= maximum_reply);
        let mut framed = (reply.len() as u32).to_be_bytes().to_vec();
        framed.extend_from_slice(reply);
        Ok(framed)
    }
}

fn authority() -> RuleAuthorityVersion {
    RuleAuthorityVersion {
        epoch: 2,
        snapshot: digest("snapshot"),
    }
}

fn challenge(nonce: &str) -> RulePeerChallenge {
    RulePeerChallenge::new(
        digest("endpoint"),
        RulePeerAction::Revoke {
            epoch: 2,
            snapshot: digest("snapshot"),
        },
        digest(nonce),
        digest("authority"),
    )
    .unwrap()
}

fn proof(nonce: &str, wrong_peer: bool) -> Option<VerifiedRulePeerProof> {
    let peer = SigningKey::from_bytes(&[7; 32]);
    let workload = SigningKey::from_bytes(&[8; 32]);
    let d = challenge(nonce);
    let proof = (if wrong_peer { &workload } else { &peer })
        .sign(&peer_challenge_message(&d))
        .to_bytes();
    PeerAdmission::from_provisioned_keys(
        digest("endpoint"),
        digest("authority"),
        peer.verifying_key().as_bytes(),
        workload.verifying_key().as_bytes(),
    )
    .unwrap()
    .admit(d, Some(&proof))
}

#[test]
fn synthetic_duplex_sends_once_only_after_exact_role_channel_and_command() {
    let sends = Cell::new(0);
    let expected = challenge("fresh");
    let command = authority();
    for candidate in [None, proof("older", false), proof("fresh", true)] {
        let channel = CoupledFixture {
            proof: candidate,
            sends: &sends,
            reply: None,
        };
        assert_eq!(
            exchange_rule_command(
                channel,
                &expected,
                RuleCommand::Revoke(&command),
                Duration::from_secs(1)
            ),
            OneShotRuleOutcome::Denied(OneShotRuleDenial::LocalPeerUnverified)
        );
    }
    let invalid = RuleAuthorityVersion {
        epoch: 2,
        snapshot: digest("wrong"),
    };
    let channel = CoupledFixture {
        proof: proof("fresh", false),
        sends: &sends,
        reply: None,
    };
    assert_eq!(
        exchange_rule_command(
            channel,
            &expected,
            RuleCommand::Revoke(&invalid),
            Duration::from_secs(1)
        ),
        OneShotRuleOutcome::Denied(OneShotRuleDenial::LocalRequestInvalid)
    );
    assert_eq!(sends.get(), 0);
    let channel = CoupledFixture {
        proof: proof("fresh", false),
        sends: &sends,
        reply: Some(r#"{"status":"revoked"}"#),
    };
    assert_eq!(
        exchange_rule_command(
            channel,
            &expected,
            RuleCommand::Revoke(&command),
            Duration::from_secs(1)
        ),
        OneShotRuleOutcome::Revoked
    );
    assert_eq!(sends.get(), 1);
}

#[test]
fn missing_or_contradictory_reply_never_triggers_a_second_send() {
    for reply in [
        None,
        Some(r#"{"status":"published"}"#),
        Some(r#"{"status":"revoked","revision":"unexpected"}"#),
        Some(r#"{"status":"denied","reason":"untrusted peer detail"}"#),
        Some(r#"{"status":"denied","reason":"candidate_changed"}"#),
        Some(r#"{"status":"awaiting_observation","reason":"candidate_changed"}"#),
    ] {
        let sends = Cell::new(0);
        let channel = CoupledFixture {
            proof: proof("fresh", false),
            sends: &sends,
            reply,
        };
        assert_eq!(
            exchange_rule_command(
                channel,
                &challenge("fresh"),
                RuleCommand::Revoke(&authority()),
                Duration::from_secs(1)
            ),
            OneShotRuleOutcome::Unknown
        );
        assert_eq!(sends.get(), 1);
    }
}

struct ServerFixture<'a> {
    proof: Option<VerifiedRulePeerProof>,
    calls: &'a Cell<usize>,
    outcome: RuleRevocationOutcome,
}

impl CoupledRuleSupervisor for ServerFixture<'_> {
    fn peer_proof(&self) -> Option<&VerifiedRulePeerProof> {
        self.proof.as_ref()
    }

    fn exchange_once(self, frame: &[u8], maximum_reply: usize, _: Duration) -> io::Result<Vec<u8>> {
        let nonce = digest("fresh");
        let connection = VerifiedRuleSupervisorConnection::new(&nonce, &self).unwrap();
        let mut receipt = Vec::new();
        serve_rule_supervisor_once(
            &mut io::Cursor::new(frame),
            &mut receipt,
            Some(&connection),
            &mut UnusedPublication,
            &mut FixtureRevoke(self.calls, self.outcome),
        )?;
        assert!(receipt.len() <= maximum_reply);
        Ok(receipt)
    }
}

impl AuthenticatedRuleSupervisorSession for ServerFixture<'_> {
    fn authorize_publication(&self, _: &Digest) -> Option<VerifiedRulePublicationReview> {
        None
    }
    fn authorize_inspection(&self, _: &Digest) -> Option<VerifiedOriginalRulePublication> {
        None
    }
    fn authorize_revocation(
        &self,
        expected: &RuleAuthorityVersion,
    ) -> Option<VerifiedRuleRevocation> {
        Some(VerifiedRuleRevocation {
            endpoint: digest("endpoint"),
            expected: expected.clone(),
        })
    }
}

struct FixtureRevoke<'a>(&'a Cell<usize>, RuleRevocationOutcome);

impl RuleSupervisorRevocationPort for FixtureRevoke<'_> {
    fn revoke_if_current(&mut self, input: &VerifiedRuleRevocation) -> RuleRevocationOutcome {
        assert_eq!(input.expected, authority());
        self.0.set(self.0.get() + 1);
        self.1
    }
}

struct UnusedPublication;

impl RulePublicationPort for UnusedPublication {
    fn observe_for_review(
        &mut self,
        _: &RulePublicationRequest<'_>,
    ) -> Option<RulePrecommitObservation> {
        panic!("revocation attempted a publication")
    }
    fn claim_attempt(&mut self, _: &Digest) -> AttemptClaim {
        panic!("revocation attempted a publication claim")
    }
    fn commit_guarded(
        &mut self,
        _: &Digest,
        _: &RulePublicationRequest<'_>,
        _: &RulePrecommitObservation,
    ) -> CommitResult {
        panic!("revocation attempted a commit")
    }
    fn observe_original_result(&mut self, _: &Digest) -> AttemptObservation {
        panic!("revocation attempted publication inspection")
    }
}

#[test]
fn actual_server_reply_observes_denial_and_unknown_without_retry() {
    for (reply, expected) in [
        (
            RuleRevocationOutcome::Denied,
            OneShotRuleOutcome::Denied(OneShotRuleDenial::RemoteRevocationDenied),
        ),
        (
            RuleRevocationOutcome::AwaitingObservation,
            OneShotRuleOutcome::Unknown,
        ),
    ] {
        let calls = Cell::new(0);
        let channel = ServerFixture {
            proof: proof("fresh", false),
            calls: &calls,
            outcome: reply,
        };
        let outcome = exchange_rule_command(
            channel,
            &challenge("fresh"),
            RuleCommand::Revoke(&authority()),
            Duration::from_secs(1),
        );
        assert_eq!(outcome, expected);
        assert_eq!(calls.get(), 1);
    }
}
