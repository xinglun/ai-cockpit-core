use super::*;
use cockpit_repository::{
    rule_supervisor_grants::{ProvisionedRuleAction, ProvisionedRuleGrant},
    rule_supervisor_transport::ConnectedRuleSupervisorIo,
};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::json;
use std::{
    io::{self, Read},
    os::unix::net::UnixStream,
    time::Duration,
};

const DEADLINE: Duration = Duration::from_secs(3);

struct WithholdReply(UnixStream);

impl Read for WithholdReply {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.0.read(bytes)
    }
}

impl Write for WithholdReply {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl ConnectedRuleSupervisorIo for WithholdReply {
    fn read_timeout(&self, remaining: Duration) -> io::Result<()> {
        self.0.set_read_timeout(Some(remaining))
    }

    fn write_timeout(&self, remaining: Duration) -> io::Result<()> {
        self.0.set_write_timeout(Some(remaining))
    }

    fn close_connection(&self) {
        self.0.close_connection();
    }
}

fn publish_frame(review: &Digest) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "action":"publish", "review":review, "rules":std::str::from_utf8(VALID_DRAFT).unwrap()
    }))
    .unwrap()
}

fn published_request_with_reply_lost(
    store: &Store<'_>,
    journal: &RuntimeRuleAttemptJournal,
    review: &VerifiedRulePublicationReview,
) {
    let key = SigningKey::from_bytes(&[41; 32]);
    let grant = ProvisionedRuleGrant::new(
        store.endpoint.clone(),
        key.verifying_key().as_bytes(),
        ProvisionedRuleAction::Publish(review.clone()),
    )
    .unwrap();
    let channel = sha("one restart fixture publication socket");
    let pending = grant.challenge_on(&channel).unwrap();
    let signature = key.sign(&pending.challenge_bytes()).to_bytes();
    let connection = pending.authenticate(&signature).unwrap();
    let (server, mut client) = UnixStream::pair().unwrap();
    client.set_read_timeout(Some(DEADLINE)).unwrap();
    let frame = publish_frame(&review.digest);
    let size = (channel.as_str().len() + frame.len()) as u32;
    client.write_all(&size.to_be_bytes()).unwrap();
    client.write_all(channel.as_str().as_bytes()).unwrap();
    client.write_all(&frame).unwrap();
    let mut sink = Sink {
        actor: sha("registered protected executor"),
        store,
        proof: review.digest.clone(),
        head: None,
    };
    let error = connection
        .serve_one_connected(
            WithholdReply(server),
            DEADLINE,
            &mut SupervisorRulePublication::new(journal, &mut sink),
            &mut Revoker(store),
        )
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    assert_eq!(client.read(&mut [0u8; 1]).unwrap(), 0);
}

#[test]
fn signed_stale_epoch_after_reopen_is_denied_and_lost_reply_never_republishes() {
    let temp = tempfile::tempdir().unwrap();
    let storage = temp.path().join("synthetic.git");
    let claims = temp.path().join("claims");
    fs::create_dir(&claims).unwrap();
    let binary = fixture_binary();
    assert!(
        call_with(
            &binary,
            temp.path(),
            &[
                "init",
                "--bare",
                "--ref-format=files",
                "-q",
                "synthetic.git"
            ],
            b""
        )
        .status
        .success()
    );
    let open = || Store {
        root: &storage,
        binary: binary.clone(),
        endpoint: sha("fixed fixture endpoint"),
    };
    let initial = State {
        epoch: 1,
        snapshot: sha("original authority"),
        active: None,
        publication: None,
    };
    let store = open();
    assert!(store.append(None, &initial));
    let h0 = store.head();
    let approved = VerifiedRulePublicationReview {
        binding: RuleChangeBinding {
            endpoint: store.endpoint.clone(),
            parent: None,
            product_policy: sha("fixed fixture policy"),
            candidate: Digest::sha256_bytes(VALID_DRAFT),
            authority: RuleAuthorityVersion {
                epoch: initial.epoch,
                snapshot: initial.snapshot,
            },
        },
        digest: sha("initial fixed review"),
    };
    {
        let dir = Dir::open_ambient_dir(&claims, ambient_authority()).unwrap();
        let journal = RuntimeRuleAttemptJournal::new(&dir, &claims);
        published_request_with_reply_lost(&store, &journal, &approved);
    }
    let h1 = store.head();
    assert_ne!(h1, h0, "the lost reply must follow a committed publication");
    assert_eq!(store.git(&["rev-parse", &format!("{h1}^")], b""), h0);
    let first_state = store.read(&h1);
    let active = first_state.active.unwrap();
    drop(store);

    let claim = fs::read_dir(&claims)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name();
    let op: Digest = format!(
        "sha256:{}",
        claim.to_str().unwrap().strip_suffix(".attempt").unwrap()
    )
    .parse()
    .unwrap();
    assert_eq!(fs::read_dir(&claims).unwrap().count(), 1);
    let store = open();
    let dir = Dir::open_ambient_dir(&claims, ambient_authority()).unwrap();
    let journal = RuntimeRuleAttemptJournal::new(&dir, &claims);
    let mut sink = Sink {
        actor: sha("registered protected executor"),
        store: &store,
        proof: approved.digest.clone(),
        head: None,
    };
    let mut publisher = SupervisorRulePublication::new(&journal, &mut sink);
    let mut revoker = Revoker(&store);
    let revoke = VerifiedRuleRevocation {
        endpoint: store.endpoint.clone(),
        expected: approved.binding.authority.clone(),
    };
    let response = signed_command(
        &store.endpoint, 42, ProvisionedRuleAction::Revoke(revoke.clone()), &sha("later revoke channel"),
        &serde_json::to_vec(&json!({"action":"revoke", "expected_epoch":revoke.expected.epoch, "expected_snapshot":revoke.expected.snapshot})).unwrap(),
        &mut publisher, &mut revoker
    );
    assert_eq!(response["status"], "revoked");
    let h2 = store.head();
    assert_eq!(store.git(&["rev-parse", &format!("{h2}^")], b""), h1);
    let current = store.read(&h2);
    assert_eq!(current.epoch, 2);
    assert_eq!(current.active.as_ref(), Some(&active));
    assert!(current.publication.is_none());

    let stale = VerifiedRulePublicationReview {
        binding: RuleChangeBinding {
            parent: Some(active.clone()),
            ..approved.binding.clone()
        },
        digest: sha("a distinct reviewed publication under the old epoch"),
    };
    let stale_frame = publish_frame(&stale.digest);
    let mut next_sink = Sink {
        actor: sha("registered protected executor"),
        store: &store,
        proof: stale.digest.clone(),
        head: None,
    };
    let response = signed_command(
        &store.endpoint,
        41,
        ProvisionedRuleAction::Publish(stale),
        &sha("new stale publisher channel"),
        &stale_frame,
        &mut SupervisorRulePublication::new(&journal, &mut next_sink),
        &mut revoker,
    );
    assert_eq!(response["reason"], "authority_changed");

    let original = VerifiedOriginalRulePublication {
        review: approved.clone(),
        rules: VALID_DRAFT.to_vec(),
    };
    let observation = || ProvisionedRuleAction::Inspect {
        operation: op.clone(),
        original: original.clone(),
    };
    let response = signed_command(
        &store.endpoint,
        43,
        observation(),
        &sha("independent readback channel"),
        &serde_json::to_vec(&json!({"action":"inspect", "operation":op})).unwrap(),
        &mut publisher,
        &mut revoker,
    );
    assert_eq!(response["status"], "original_publication_observed");
    assert_eq!(response["revision"], serde_json::to_value(&active).unwrap());
    let response = signed_command(
        &store.endpoint,
        43,
        observation(),
        &sha("observer may not republish"),
        &publish_frame(&approved.digest),
        &mut publisher,
        &mut revoker,
    );
    assert_eq!(response["status"], "authorization_unavailable");

    let response = signed_command(
        &store.endpoint,
        43,
        observation(),
        &sha("observer may not revoke"),
        &serde_json::to_vec(&json!({"action":"revoke", "expected_epoch": current.epoch, "expected_snapshot":current.snapshot})).unwrap(),
        &mut publisher,
        &mut revoker,
    );
    assert_eq!(response["status"], "authorization_unavailable");
    let response = signed_command(
        &store.endpoint,
        43,
        observation(),
        &sha("inspect grant cannot borrow a different operation"),
        &serde_json::to_vec(&json!({"action":"inspect", "operation":sha("different operation")}))
            .unwrap(),
        &mut publisher,
        &mut revoker,
    );
    assert_eq!(response["status"], "authorization_unavailable");
    let approved_frame = publish_frame(&approved.digest);
    let response = signed_command(
        &store.endpoint,
        41,
        ProvisionedRuleAction::Publish(approved),
        &sha("original op retry after reply loss"),
        &approved_frame,
        &mut publisher,
        &mut revoker,
    );
    assert_eq!(response["status"], "published");
    assert_eq!(response["revision"], serde_json::to_value(&active).unwrap());
    assert_eq!(store.head(), h2);
    assert_eq!(fs::read_dir(&claims).unwrap().count(), 1);
    assert!(!storage.join(format!("{REF}.lock")).exists());
}
