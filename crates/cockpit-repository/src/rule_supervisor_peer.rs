use cockpit_core::Digest;
use ed25519_dalek::{Signature, VerifyingKey};

mod admission_rule;
pub mod duplex;
use admission_rule::peer_proof_admitted;

const PEER_DOMAIN: &[u8] = b"ai-cockpit/rule-supervisor-peer/v1\0";

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RulePeerAction {
    Publish(Digest),
    Inspect(Digest),
    Revoke { epoch: u64, snapshot: Digest },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RulePeerChallenge {
    endpoint: Digest,
    action: RulePeerAction,
    channel_nonce: Digest,
    receiver_authority: Digest,
}

impl RulePeerChallenge {
    pub fn new(
        endpoint: Digest,
        action: RulePeerAction,
        channel_nonce: Digest,
        receiver_authority: Digest,
    ) -> Option<Self> {
        let action_digest = match &action {
            RulePeerAction::Publish(operation) | RulePeerAction::Inspect(operation) => operation,
            RulePeerAction::Revoke { epoch: 0, .. } => return None,
            RulePeerAction::Revoke { snapshot, .. } => snapshot,
        };
        for digest in [
            &endpoint,
            action_digest,
            &channel_nonce,
            &receiver_authority,
        ] {
            digest.as_str().parse::<Digest>().ok()?;
        }
        Some(Self {
            endpoint,
            action,
            channel_nonce,
            receiver_authority,
        })
    }
}

pub fn peer_challenge_message(challenge: &RulePeerChallenge) -> Vec<u8> {
    let mut body = Vec::with_capacity(PEER_DOMAIN.len() + 4 * 71 + 9);
    body.extend_from_slice(PEER_DOMAIN);
    for digest in [
        &challenge.endpoint,
        &challenge.channel_nonce,
        &challenge.receiver_authority,
    ] {
        body.extend_from_slice(digest.as_str().as_bytes());
    }
    match &challenge.action {
        RulePeerAction::Publish(operation) => {
            body.push(1);
            body.extend_from_slice(operation.as_str().as_bytes());
        }
        RulePeerAction::Inspect(operation) => {
            body.push(2);
            body.extend_from_slice(operation.as_str().as_bytes());
        }
        RulePeerAction::Revoke { epoch, snapshot } => {
            body.push(3);
            body.extend_from_slice(&epoch.to_be_bytes());
            body.extend_from_slice(snapshot.as_str().as_bytes());
        }
    }
    body
}

pub struct PeerAdmission {
    endpoint: Digest,
    receiver_authority: Digest,
    peer_key: VerifyingKey,
}

impl PeerAdmission {
    pub fn from_provisioned_keys(
        endpoint: Digest,
        receiver_authority: Digest,
        peer_key: &[u8; 32],
        workload_key: &[u8; 32],
    ) -> Option<Self> {
        endpoint.as_str().parse::<Digest>().ok()?;
        receiver_authority.as_str().parse::<Digest>().ok()?;
        let peer_key = VerifyingKey::from_bytes(peer_key).ok()?;
        let worker_key = VerifyingKey::from_bytes(workload_key).ok()?;
        if peer_key == worker_key || peer_key.is_weak() || worker_key.is_weak() {
            return None;
        }
        Some(Self {
            endpoint,
            receiver_authority,
            peer_key,
        })
    }

    pub fn admit(
        self,
        challenge: RulePeerChallenge,
        peer_proof: Option<&[u8; 64]>,
    ) -> Option<VerifiedRulePeerProof> {
        if !peer_proof_admitted!(
            challenge.endpoint == self.endpoint,
            challenge.receiver_authority == self.receiver_authority,
            peer_proof.is_some_and(|proof| {
                self.peer_key
                    .verify_strict(
                        &peer_challenge_message(&challenge),
                        &Signature::from_bytes(proof),
                    )
                    .is_ok()
            })
        ) {
            return None;
        }
        Some(VerifiedRulePeerProof(challenge))
    }
}

pub struct VerifiedRulePeerProof(RulePeerChallenge);

impl VerifiedRulePeerProof {
    pub fn challenge(&self) -> &RulePeerChallenge {
        &self.0
    }
}
