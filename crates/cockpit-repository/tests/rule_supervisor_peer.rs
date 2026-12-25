use cockpit_core::Digest;
use cockpit_repository::rule_supervisor_peer::{
    PeerAdmission, RulePeerAction, RulePeerChallenge, peer_challenge_message,
};
use ed25519_dalek::{Signer, SigningKey};

fn d(value: &str) -> Digest {
    Digest::sha256_bytes(value.as_bytes())
}

fn request() -> RulePeerChallenge {
    RulePeerChallenge::new(
        d("endpoint"),
        RulePeerAction::Publish(d("exact-operation")),
        d("fresh-channel"),
        d("current-authority"),
    )
    .unwrap()
}

#[test]
fn exact_peer_role_and_context_are_required_before_callback() {
    let server = SigningKey::from_bytes(&[11; 32]);
    let worker = SigningKey::from_bytes(&[42; 32]);
    let request = request();
    let proof = server.sign(&peer_challenge_message(&request)).to_bytes();
    let admission = || {
        PeerAdmission::from_provisioned_keys(
            d("endpoint"),
            d("current-authority"),
            server.verifying_key().as_bytes(),
            worker.verifying_key().as_bytes(),
        )
        .unwrap()
    };
    let mut sends = 0;
    for signature in [
        None,
        Some(worker.sign(&peer_challenge_message(&request)).to_bytes()),
    ] {
        if admission()
            .admit(request.clone(), signature.as_ref())
            .is_some()
        {
            sends += 1;
        }
    }
    assert_eq!(sends, 0);
    let verified = admission().admit(request.clone(), Some(&proof)).unwrap();
    assert_eq!(verified.challenge(), &request);
    assert!(
        PeerAdmission::from_provisioned_keys(
            d("endpoint"),
            d("current-authority"),
            server.verifying_key().as_bytes(),
            server.verifying_key().as_bytes()
        )
        .is_none()
    );
}

#[test]
fn verifier_rejects_signature_from_a_different_endpoint_action_channel_or_authority() {
    let server = SigningKey::from_bytes(&[11; 32]);
    let worker = SigningKey::from_bytes(&[42; 32]);
    let valid = server.sign(&peer_challenge_message(&request())).to_bytes();
    let cases = [
        (
            "other-endpoint",
            RulePeerAction::Publish(d("exact-operation")),
            "fresh-channel",
            "current-authority",
        ),
        (
            "endpoint",
            RulePeerAction::Inspect(d("exact-operation")),
            "fresh-channel",
            "current-authority",
        ),
        (
            "endpoint",
            RulePeerAction::Publish(d("other-operation")),
            "fresh-channel",
            "current-authority",
        ),
        (
            "endpoint",
            RulePeerAction::Publish(d("exact-operation")),
            "prior-channel",
            "current-authority",
        ),
        (
            "endpoint",
            RulePeerAction::Publish(d("exact-operation")),
            "fresh-channel",
            "prior-authority",
        ),
        (
            "endpoint",
            RulePeerAction::Revoke {
                epoch: 1,
                snapshot: d("snapshot"),
            },
            "fresh-channel",
            "current-authority",
        ),
    ];
    for (endpoint, action, nonce, authority) in cases {
        let changed = RulePeerChallenge::new(d(endpoint), action, d(nonce), d(authority)).unwrap();
        let verifier = PeerAdmission::from_provisioned_keys(
            d("endpoint"),
            d("current-authority"),
            server.verifying_key().as_bytes(),
            worker.verifying_key().as_bytes(),
        )
        .unwrap();
        assert!(verifier.admit(changed, Some(&valid)).is_none());
    }
}

#[test]
fn peer_and_workload_signature_domains_do_not_interchange() {
    let server = SigningKey::from_bytes(&[11; 32]);
    let worker = SigningKey::from_bytes(&[42; 32]);
    let request = request();
    let peer = peer_challenge_message(&request);
    let prefix = b"ai-cockpit/rule-supervisor-peer/v1\0";
    let mut workload = b"ai-cockpit/rule-supervisor-workload/v1\0".to_vec();
    workload.extend_from_slice(peer.strip_prefix(prefix).unwrap());
    let wrong_role = server.sign(&workload).to_bytes();
    let verifier = PeerAdmission::from_provisioned_keys(
        d("endpoint"),
        d("current-authority"),
        server.verifying_key().as_bytes(),
        worker.verifying_key().as_bytes(),
    )
    .unwrap();
    assert!(verifier.admit(request, Some(&wrong_role)).is_none());
}
