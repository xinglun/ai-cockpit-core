use super::*;
use cockpit_repository::governance::rule_publication::supervisor_entry::{
    AuthenticatedRuleSupervisorSession, RuleRevocationOutcome, RuleSupervisorResult,
    RuleSupervisorRevocationPort, VerifiedOriginalRulePublication, VerifiedRulePublicationReview,
    VerifiedRuleRevocation, dispatch_rule_supervisor,
};
use serde_json::json;

struct Session {
    binding: RuleChangeBinding,
    receipt: Digest,
    publish: bool,
    inspect: bool,
    revoke: bool,
}

impl Session {
    fn review(&self) -> VerifiedRulePublicationReview {
        VerifiedRulePublicationReview {
            binding: self.binding.clone(),
            digest: self.receipt.clone(),
        }
    }
}

impl AuthenticatedRuleSupervisorSession for Session {
    fn authorize_publication(&self, _: &Digest) -> Option<VerifiedRulePublicationReview> {
        self.publish.then(|| self.review())
    }

    fn authorize_inspection(&self, _: &Digest) -> Option<VerifiedOriginalRulePublication> {
        self.inspect.then(|| VerifiedOriginalRulePublication {
            review: self.review(),
            rules: VALID_DRAFT.to_vec(),
        })
    }

    fn authorize_revocation(&self, _: &RuleAuthorityVersion) -> Option<VerifiedRuleRevocation> {
        self.revoke.then(|| VerifiedRuleRevocation {
            endpoint: self.binding.endpoint.clone(),
            expected: self.binding.authority.clone(),
        })
    }
}

#[derive(Default)]
struct Revocation(usize);

impl RuleSupervisorRevocationPort for Revocation {
    fn revoke_if_current(&mut self, _: &VerifiedRuleRevocation) -> RuleRevocationOutcome {
        self.0 += 1;
        RuleRevocationOutcome::AwaitingObservation
    }
}

#[test]
fn typed_supervisor_requires_injected_roles_and_never_accepts_client_authority() {
    let (mut publication, binding, receipt) = host();
    let mut revoke = Revocation::default();
    let publish = json!({
        "action":"publish", "review":receipt, "rules":String::from_utf8_lossy(VALID_DRAFT)
    });
    let observe = |operation: &Digest| json!({"action":"inspect","operation":operation});
    let withdrawal = |snapshot: &Digest| {
        json!({
            "action":"revoke", "expected_epoch":binding.authority.epoch, "expected_snapshot":snapshot
        })
    };
    let run = |value: &serde_json::Value,
               session: Option<&dyn AuthenticatedRuleSupervisorSession>,
               publication: &mut Host,
               revoke: &mut Revocation| {
        dispatch_rule_supervisor(
            &serde_json::to_vec(value).unwrap(),
            session,
            publication,
            revoke,
        )
    };

    let no_roles = Session {
        binding: binding.clone(),
        receipt: receipt.clone(),
        publish: false,
        inspect: false,
        revoke: false,
    };
    let publisher = Session {
        publish: true,
        ..Session {
            binding: binding.clone(),
            receipt: receipt.clone(),
            publish: false,
            inspect: false,
            revoke: false,
        }
    };
    let observer = Session {
        inspect: true,
        ..Session {
            binding: binding.clone(),
            receipt: receipt.clone(),
            publish: false,
            inspect: false,
            revoke: false,
        }
    };
    let revoker = Session {
        revoke: true,
        ..no_roles
    };
    let read = observe(&sha("unknown"));
    let withdraw = withdrawal(&binding.authority.snapshot);
    for value in [&publish, &read, &withdraw] {
        assert_eq!(
            run(value, None, &mut publication, &mut revoke),
            RuleSupervisorResult::Unsupported
        );
    }
    for (field, value) in [
        ("repo", json!("untrusted target")),
        ("role", json!("approver")),
        ("authority", json!(true)),
        ("command", json!(["arbitrary-action"])),
    ] {
        let mut invalid = publish.clone();
        invalid[field] = value;
        assert_eq!(
            run(&invalid, Some(&publisher), &mut publication, &mut revoke),
            RuleSupervisorResult::InvalidRequest
        );
    }
    assert_eq!(
        run(&publish, Some(&observer), &mut publication, &mut revoke),
        RuleSupervisorResult::AuthorizationUnavailable
    );
    assert_eq!(
        run(&withdraw, Some(&publisher), &mut publication, &mut revoke),
        RuleSupervisorResult::AuthorizationUnavailable
    );
    assert_eq!(
        run(
            &withdrawal(&sha("different authority snapshot")),
            Some(&revoker),
            &mut publication,
            &mut revoke
        ),
        RuleSupervisorResult::AuthorizationUnavailable
    );
    let oversized = vec![b' '; 129 * 1024];
    assert_eq!(
        dispatch_rule_supervisor(&oversized, Some(&publisher), &mut publication, &mut revoke),
        RuleSupervisorResult::InvalidRequest
    );
    assert_eq!(revoke.0, 0);
    assert!(publication.claimed.is_empty());
    assert_eq!(publication.commits, 0);

    let wrong_review = json!({"action":"publish", "review":sha("different review"), "rules":String::from_utf8_lossy(VALID_DRAFT)});
    assert_eq!(
        run(
            &wrong_review,
            Some(&publisher),
            &mut publication,
            &mut revoke
        ),
        RuleSupervisorResult::AuthorizationUnavailable
    );
    let wrong_bytes =
        json!({"action":"publish", "review":receipt, "rules":"schema_version=1\nrules=[]\n"});
    assert_eq!(
        run(
            &wrong_bytes,
            Some(&publisher),
            &mut publication,
            &mut revoke
        ),
        RuleSupervisorResult::Publication(PublicationResult::Blocked(
            RuleChangeBlock::CandidateChanged
        ))
    );
    assert_eq!(publication.commits, 0);
    assert_eq!(
        run(&publish, Some(&publisher), &mut publication, &mut revoke),
        RuleSupervisorResult::Publication(PublicationResult::Published(sha(
            "remote commit revision"
        )))
    );
    let operation = publication.claimed.iter().next().unwrap().clone();
    assert_eq!(
        run(
            &observe(&operation),
            Some(&publisher),
            &mut publication,
            &mut revoke
        ),
        RuleSupervisorResult::AuthorizationUnavailable
    );
    assert_eq!(
        run(&read, Some(&observer), &mut publication, &mut revoke),
        RuleSupervisorResult::AuthorizationUnavailable
    );
    assert_eq!(
        run(
            &observe(&operation),
            Some(&observer),
            &mut publication,
            &mut revoke
        ),
        RuleSupervisorResult::Inspection(PublicationResult::Published(sha(
            "remote commit revision"
        )))
    );
    assert_eq!(publication.commits, 1);
    assert_eq!(
        run(&withdraw, Some(&revoker), &mut publication, &mut revoke),
        RuleSupervisorResult::Revocation(RuleRevocationOutcome::AwaitingObservation)
    );
    assert_eq!(revoke.0, 1);
}

#[test]
fn private_supervisor_frame_rejects_missing_or_wrong_channel_before_dispatch() {
    use cockpit_repository::rule_supervisor_transport::{
        VerifiedRuleSupervisorConnection, serve_rule_supervisor_once,
    };
    use std::io::{self, Read, Write};

    fn frame(binding: &Digest, input: &[u8]) -> Vec<u8> {
        let mut frame = ((binding.as_str().len() + input.len()) as u32)
            .to_be_bytes()
            .to_vec();
        frame.extend_from_slice(binding.as_str().as_bytes());
        frame.extend_from_slice(input);
        frame
    }

    fn native(
        packet: &[u8],
        context: Option<(&Digest, &Session)>,
        host: &mut Host,
        revocation: &mut Revocation,
    ) -> serde_json::Value {
        let (mut input, mut sender) = io::pipe().unwrap();
        let (mut receiver, mut output) = io::pipe().unwrap();
        std::thread::scope(|scope| {
            let remote = scope.spawn(move || {
                let connection = context.map(|(binding, session)| {
                    VerifiedRuleSupervisorConnection::new(binding, session).unwrap()
                });
                serve_rule_supervisor_once(
                    &mut input,
                    &mut output,
                    connection.as_ref(),
                    host,
                    revocation,
                )
            });
            sender.write_all(packet).unwrap();
            drop(sender);
            let mut size = [0; 4];
            receiver.read_exact(&mut size).unwrap();
            let count = u32::from_be_bytes(size) as usize;
            assert!(count <= 1024);
            let mut bytes = vec![0u8; count];
            receiver.read_exact(&mut bytes).unwrap();
            remote.join().unwrap().unwrap();
            serde_json::from_slice(&bytes).unwrap()
        })
    }

    let (mut publication, reviewed, receipt) = host();
    let mut revoke = Revocation::default();
    let binding = sha("trusted connection correlation");
    let unrelated = sha("another connection correlation");
    let publisher = Session {
        binding: reviewed.clone(),
        receipt: receipt.clone(),
        publish: true,
        inspect: false,
        revoke: false,
    };
    let observer = Session {
        binding: reviewed,
        receipt: receipt.clone(),
        publish: false,
        inspect: true,
        revoke: false,
    };
    let publish = serde_json::to_vec(&json!({
        "action":"publish", "review":receipt, "rules":String::from_utf8_lossy(VALID_DRAFT)
    }))
    .unwrap();

    struct NeverRead;
    impl Read for NeverRead {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            panic!("unprovisioned launcher must not consume a client frame")
        }
    }
    let mut refused = Vec::new();
    serve_rule_supervisor_once(
        &mut NeverRead,
        &mut refused,
        None,
        &mut publication,
        &mut revoke,
    )
    .unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&refused[4..]).unwrap(),
        json!({"status":"unsupported"})
    );

    let mut wrong = frame(&unrelated, &publish);
    wrong.truncate(4 + unrelated.as_str().len());
    assert_eq!(
        native(
            &wrong,
            Some((&binding, &publisher)),
            &mut publication,
            &mut revoke
        ),
        json!({"status":"binding_mismatch"})
    );
    assert_eq!(
        native(
            &u32::MAX.to_be_bytes(),
            Some((&binding, &publisher)),
            &mut publication,
            &mut revoke
        ),
        json!({"status":"invalid_frame"})
    );
    let mut broken = frame(&binding, &publish);
    broken.pop();
    assert_eq!(
        native(
            &broken,
            Some((&binding, &publisher)),
            &mut publication,
            &mut revoke
        ),
        json!({"status":"invalid_frame"})
    );
    assert_eq!(
        native(
            &frame(&binding, &publish),
            Some((&binding, &observer)),
            &mut publication,
            &mut revoke
        ),
        json!({"status":"authorization_unavailable"})
    );
    assert_eq!(publication.commits, 0);
    assert!(publication.claimed.is_empty());
    assert_eq!(revoke.0, 0);

    let expected = json!({"status":"published","revision":sha("remote commit revision")});
    assert_eq!(
        native(
            &frame(&binding, &publish),
            Some((&binding, &publisher)),
            &mut publication,
            &mut revoke
        ),
        expected
    );

    let operation = publication.claimed.iter().next().unwrap();
    let inspect = serde_json::to_vec(&json!({"action":"inspect","operation":operation})).unwrap();
    let read_packet = frame(&binding, &inspect);
    assert_eq!(
        native(
            &read_packet,
            Some((&binding, &publisher)),
            &mut publication,
            &mut revoke
        ),
        json!({"status":"authorization_unavailable"})
    );
    assert_eq!(
        native(
            &read_packet,
            Some((&binding, &observer)),
            &mut publication,
            &mut revoke
        ),
        json!({"status":"original_publication_observed","revision":sha("remote commit revision")})
    );
    assert_eq!(publication.commits, 1);
    assert_eq!(revoke.0, 0);
}

#[path = "private_supervisor_lifecycle.rs"]
mod private_supervisor_lifecycle;

#[cfg(unix)]
#[test]
fn connected_supervisor_owns_deadline_and_shuts_down_existing_socket() {
    use cockpit_repository::rule_supervisor_transport::{
        VerifiedRuleSupervisorConnection, serve_connected_rule_supervisor_once,
    };
    use std::io::{ErrorKind, Read, Write};
    use std::os::unix::net::UnixStream;
    use std::time::{Duration, Instant};

    let (mut publication, reviewed, receipt) = host();
    let session = Session {
        binding: reviewed,
        receipt: receipt.clone(),
        publish: true,
        inspect: false,
        revoke: false,
    };
    let correlation = sha("verified operator channel for fixture");
    let connection = VerifiedRuleSupervisorConnection::new(&correlation, &session).unwrap();
    let mut revoke = Revocation::default();
    let budget = Duration::from_millis(150);
    let body = serde_json::to_vec(&json!({
        "action":"publish", "review":receipt, "rules":String::from_utf8_lossy(VALID_DRAFT)
    }))
    .unwrap();
    let prefix_size = correlation.as_str().len();
    let mut frame = ((prefix_size + body.len()) as u32).to_be_bytes().to_vec();
    frame.extend_from_slice(correlation.as_str().as_bytes());
    frame.extend_from_slice(&body);

    for sent in [b"".as_slice(), &frame[..frame.len() - 1]] {
        let (server, mut peer) = UnixStream::pair().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        peer.write_all(sent).unwrap();
        let started = Instant::now();
        let error = serve_connected_rule_supervisor_once(
            server,
            budget,
            Some(&connection),
            &mut publication,
            &mut revoke,
        )
        .unwrap_err();
        assert!(matches!(
            error.kind(),
            ErrorKind::WouldBlock | ErrorKind::TimedOut
        ));
        assert!(started.elapsed() >= Duration::from_millis(100));
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(peer.read(&mut [0u8; 1]).unwrap(), 0);
        assert_eq!(publication.commits, 0);
        assert!(publication.claimed.is_empty());
    }

    {
        use cockpit_repository::rule_supervisor_transport::ConnectedRuleSupervisorIo;
        use std::io::{self, Cursor};
        use std::sync::atomic::{AtomicBool, Ordering};
        struct Late<'a> {
            bytes: Cursor<&'a [u8]>,
            closed: &'a AtomicBool,
        }
        impl Read for Late<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                if self.bytes.position() >= 75 {
                    std::thread::sleep(Duration::from_millis(130));
                }
                self.bytes.read(buf)
            }
        }
        impl Write for Late<'_> {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                panic!("late frame must not write a success response")
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        impl ConnectedRuleSupervisorIo for Late<'_> {
            fn read_timeout(&self, _: Duration) -> io::Result<()> {
                Ok(())
            }
            fn write_timeout(&self, _: Duration) -> io::Result<()> {
                Ok(())
            }
            fn close_connection(&self) {
                self.closed.store(true, Ordering::Relaxed);
            }
        }
        let closed = AtomicBool::new(false);
        let late = Late {
            bytes: Cursor::new(frame.as_slice()),
            closed: &closed,
        };
        let error = serve_connected_rule_supervisor_once(
            late,
            Duration::from_millis(80),
            Some(&connection),
            &mut publication,
            &mut revoke,
        )
        .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::TimedOut);
        assert!(closed.load(Ordering::Relaxed));
        assert!(publication.claimed.is_empty());
        assert_eq!(publication.commits, 0);
    }

    for (trusted, expected) in [
        (None, json!({"status":"unsupported"})),
        (
            Some(&connection),
            json!({"status":"published","revision":sha("remote commit revision")}),
        ),
    ] {
        let (server, mut peer) = UnixStream::pair().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        if trusted.is_some() {
            peer.write_all(&frame).unwrap();
        }
        serve_connected_rule_supervisor_once(
            server,
            Duration::from_secs(2),
            trusted,
            &mut publication,
            &mut revoke,
        )
        .unwrap();
        let mut received = Vec::new();
        peer.read_to_end(&mut received).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&received[4..]).unwrap(),
            expected
        );
    }
    assert_eq!(publication.commits, 1);
    assert_eq!(revoke.0, 0);
}

#[test]
fn provisioned_workload_proof_is_bound_to_exact_role_endpoint_review_and_channel() {
    use cockpit_repository::rule_supervisor_grants::{ProvisionedRuleAction, ProvisionedRuleGrant};
    use ed25519_dalek::{Signer, SigningKey};

    let (mut publication, binding, digest) = host();
    let initial = VerifiedRulePublicationReview {
        binding: binding.clone(),
        digest: digest.clone(),
    };
    let workload = SigningKey::from_bytes(&[44; 32]);
    let alternate = SigningKey::from_bytes(&[45; 32]);
    let key = workload.verifying_key().to_bytes();
    let channel = sha("operator-provisioned live channel");
    let another_channel = sha("other operator channel");
    let prove = |grant: &ProvisionedRuleGrant, name: &Digest| {
        workload
            .sign(&grant.challenge_on(name).unwrap().challenge_bytes())
            .to_bytes()
    };

    let scoped = ProvisionedRuleGrant::new(
        binding.endpoint.clone(),
        &key,
        ProvisionedRuleAction::Publish(initial.clone()),
    )
    .unwrap();
    assert!(
        ProvisionedRuleGrant::new(
            sha("unrelated repository or ref"),
            &key,
            ProvisionedRuleAction::Publish(initial.clone()),
        )
        .is_none()
    );
    let challenge = scoped.challenge_on(&channel).unwrap().challenge_bytes();
    let proof = prove(&scoped, &channel);
    assert!(
        scoped
            .challenge_on(&channel)
            .unwrap()
            .authenticate(&alternate.sign(&challenge).to_bytes())
            .is_none()
    );
    assert!(
        scoped
            .challenge_on(&another_channel)
            .unwrap()
            .authenticate(&proof)
            .is_none()
    );
    let reconfigured = ProvisionedRuleGrant::new(
        binding.endpoint.clone(),
        &key,
        ProvisionedRuleAction::Publish(VerifiedRulePublicationReview {
            digest: sha("unrelated review"),
            ..initial.clone()
        }),
    )
    .unwrap();
    assert!(
        reconfigured
            .challenge_on(&channel)
            .unwrap()
            .authenticate(&proof)
            .is_none()
    );
    let revoker = ProvisionedRuleGrant::new(
        binding.endpoint.clone(),
        &key,
        ProvisionedRuleAction::Revoke(VerifiedRuleRevocation {
            endpoint: binding.endpoint.clone(),
            expected: binding.authority.clone(),
        }),
    )
    .unwrap();
    assert!(
        revoker
            .challenge_on(&channel)
            .unwrap()
            .authenticate(&proof)
            .is_none()
    );

    let authenticated = scoped
        .challenge_on(&channel)
        .unwrap()
        .authenticate(&proof)
        .unwrap();
    assert!(
        authenticated
            .authorize_revocation(&binding.authority)
            .is_none()
    );
    let action =
        json!({"action":"publish", "review":digest, "rules":String::from_utf8_lossy(VALID_DRAFT)});
    let bytes = serde_json::to_vec(&action).unwrap();
    assert!(publication.claimed.is_empty());
    assert!(
        authenticated
            .authorize_inspection(&sha("arbitrary operation"))
            .is_none()
    );
    #[cfg(unix)]
    {
        use std::io::{Read, Write};
        use std::os::unix::net::UnixStream;
        use std::time::Duration;
        let (server, mut peer) = UnixStream::pair().unwrap();
        let length = (channel.as_str().len() + bytes.len()) as u32;
        peer.write_all(&length.to_be_bytes()).unwrap();
        peer.write_all(channel.as_str().as_bytes()).unwrap();
        peer.write_all(&bytes).unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        authenticated
            .serve_one_connected(
                server,
                Duration::from_secs(2),
                &mut publication,
                &mut Revocation::default(),
            )
            .unwrap();
        let mut reply = Vec::new();
        peer.read_to_end(&mut reply).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&reply[4..]).unwrap(),
            json!({"status":"published", "revision":sha("remote commit revision")})
        );
    }
    #[cfg(not(unix))]
    assert_eq!(
        dispatch_rule_supervisor(
            &bytes,
            Some(&authenticated),
            &mut publication,
            &mut Revocation::default(),
        ),
        RuleSupervisorResult::Publication(PublicationResult::Published(sha(
            "remote commit revision"
        )))
    );
    let operation = publication.claimed.iter().next().unwrap().clone();
    let observer = ProvisionedRuleGrant::new(
        binding.endpoint.clone(),
        &key,
        ProvisionedRuleAction::Inspect {
            operation: operation.clone(),
            original: VerifiedOriginalRulePublication {
                review: initial,
                rules: VALID_DRAFT.to_vec(),
            },
        },
    )
    .unwrap();
    assert!(
        observer
            .challenge_on(&channel)
            .unwrap()
            .authenticate(&proof)
            .is_none()
    );
    let observed = observer
        .challenge_on(&channel)
        .unwrap()
        .authenticate(&prove(&observer, &channel))
        .unwrap();
    assert!(observed.authorize_publication(&digest).is_none());
    assert!(
        observed
            .authorize_inspection(&sha("other operation"))
            .is_none()
    );
    assert!(observed.authorize_inspection(&operation).is_some());
    assert_eq!(publication.commits, 1);
}
