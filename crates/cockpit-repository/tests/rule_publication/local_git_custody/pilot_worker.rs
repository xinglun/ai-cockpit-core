use super::*;
use cockpit_repository::rule_supervisor_grants::{ProvisionedRuleAction, ProvisionedRuleGrant};
use std::{
    io::{self, Read},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    time::{Duration, Instant},
};

const ROOT: &str = "/fixture";
const SOCKET: &str = "/fixture/ipc/publish.sock";
const BINDING_BYTES: usize = 32;
const DEADLINE: Duration = Duration::from_secs(5);

fn accept_until(listener: &UnixListener, end: Instant) -> io::Result<UnixStream> {
    listener.set_nonblocking(true)?;
    loop {
        if Instant::now() >= end {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match listener.accept() {
            Ok((stream, _)) => return Ok(stream),
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(err) => return Err(err),
        }
    }
}

fn serve_publisher(
    mut peer: UnixStream,
    store: &Store<'_>,
    binding: RuleChangeBinding,
    key: &[u8; 32],
    journal: &impl cockpit_repository::governance::rule_publication::runtime_port::RuleAttemptJournalPort,
) -> io::Result<()> {
    let deadline = Instant::now() + DEADLINE;
    let mut nonce = [0; BINDING_BYTES];
    fs::File::open("/dev/urandom")?.read_exact(&mut nonce)?;
    let channel = Digest::sha256_bytes(&nonce);
    let proof = sha("fixed fixture review");
    let grant = ProvisionedRuleGrant::new(
        store.endpoint.clone(),
        key,
        ProvisionedRuleAction::Publish(VerifiedRulePublicationReview {
            binding,
            digest: proof.clone(),
        }),
    )
    .ok_or(io::ErrorKind::PermissionDenied)?;
    let pending = grant
        .challenge_on(&channel)
        .ok_or(io::ErrorKind::PermissionDenied)?;
    let challenge = pending.challenge_bytes();
    peer.set_write_timeout(Some(DEADLINE))?;
    peer.write_all(&u32::try_from(challenge.len()).unwrap().to_be_bytes())?;
    peer.write_all(&challenge)?;
    let mut signature = [0; 64];
    let mut received = 0;
    while received < signature.len() {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or(io::ErrorKind::TimedOut)?;
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        peer.set_read_timeout(Some(remaining))?;
        let read = peer.read(&mut signature[received..])?;
        if read == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        received += read;
    }
    let authenticated = pending
        .authenticate(&signature)
        .ok_or(io::ErrorKind::PermissionDenied)?;
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .ok_or(io::ErrorKind::TimedOut)?;
    let mut sink = Sink {
        actor: sha("registered protected executor"),
        store,
        proof,
        head: None,
    };
    authenticated.serve_one_connected(
        peer,
        remaining,
        &mut SupervisorRulePublication::new(journal, &mut sink),
        &mut Revoker(store),
    )
}

#[test]
#[ignore = "requires operator-provisioned disposable fixture mounts; never run on a host checkout"]
fn fixed_isolated_publisher_worker() {
    run_fixed_publisher_worker(true);
}

#[test]
#[ignore = "requires disposable ordinary client and its isolated fixture mounts"]
fn fixed_isolated_ordinary_denial_worker() {
    run_fixed_publisher_worker(false);
}

fn run_fixed_publisher_worker(expect_publication: bool) {
    assert!(option_env!("COCKPIT_FIXTURE_GIT_BINARY").is_some());
    assert!(option_env!("COCKPIT_FIXTURE_GIT_DIGEST").is_some());
    let root = Path::new(ROOT);
    let claims = root.join("runtime/claims");
    let key_file = root.join("authority/publisher.public");
    assert_eq!(fs::metadata(&key_file).unwrap().len(), 32);
    let key: [u8; 32] = fs::read(key_file).unwrap().try_into().unwrap();
    let storage = root.join("runtime/synthetic.git");
    let store = Store {
        root: &storage,
        binary: fixture_binary(),
        endpoint: sha("fixed fixture endpoint"),
    };
    let initial = store.head();
    let state = store.read(&initial);
    assert_eq!(state.epoch, 1);
    assert_eq!(state.snapshot, sha("original authority"));
    assert!(state.active.is_none());
    let binding = RuleChangeBinding {
        endpoint: store.endpoint.clone(),
        parent: None,
        product_policy: sha("fixed fixture policy"),
        candidate: Digest::sha256_bytes(VALID_DRAFT),
        authority: RuleAuthorityVersion {
            epoch: state.epoch,
            snapshot: state.snapshot,
        },
    };
    let retained = Dir::open_ambient_dir(&claims, ambient_authority()).unwrap();
    let journal = RuntimeRuleAttemptJournal::new(&retained, &claims);
    assert_eq!(fs::read_dir(&claims).unwrap().count(), 0);
    let listener = UnixListener::bind(SOCKET).unwrap();
    let result = fs::set_permissions(SOCKET, fs::Permissions::from_mode(0o660))
        .and_then(|()| accept_until(&listener, Instant::now() + DEADLINE))
        .and_then(|peer| serve_publisher(peer, &store, binding, &key, &journal));
    drop(listener);
    fs::remove_file(SOCKET).unwrap();
    if expect_publication {
        result.unwrap();
        let next = store.head();
        assert_ne!(next, initial);
        let state = store.read(&next);
        assert!(state.active.is_some() && state.publication.is_some());
        assert_eq!(state.epoch, 1);
        assert_eq!(fs::read_dir(&claims).unwrap().count(), 1);
    } else {
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(store.head(), initial);
        assert_eq!(fs::read_dir(&claims).unwrap().count(), 0);
    }
}

#[test]
#[ignore = "requires separate disposable publisher identity and a running fixture worker"]
fn fixed_isolated_publisher_client() {
    use ed25519_dalek::{Signer, SigningKey};
    let key_path = "/fixture/identity/publisher.private";
    assert_eq!(fs::metadata(key_path).unwrap().len(), 32);
    let bytes: [u8; 32] = fs::read(key_path).unwrap().try_into().unwrap();
    let key = SigningKey::from_bytes(&bytes);
    let endpoint = sha("fixed fixture endpoint");
    let receipt = sha("fixed fixture review");
    let grant = ProvisionedRuleGrant::new(
        endpoint.clone(),
        key.verifying_key().as_bytes(),
        ProvisionedRuleAction::Publish(VerifiedRulePublicationReview {
            binding: RuleChangeBinding {
                endpoint,
                parent: None,
                product_policy: sha("fixed fixture policy"),
                candidate: Digest::sha256_bytes(VALID_DRAFT),
                authority: RuleAuthorityVersion {
                    epoch: 1,
                    snapshot: sha("original authority"),
                },
            },
            digest: receipt.clone(),
        }),
    )
    .unwrap();
    let mut peer = UnixStream::connect(SOCKET).unwrap();
    peer.set_read_timeout(Some(DEADLINE)).unwrap();
    peer.set_write_timeout(Some(DEADLINE)).unwrap();
    let mut length = [0; 4];
    peer.read_exact(&mut length).unwrap();
    let announced = usize::try_from(u32::from_be_bytes(length)).unwrap();
    let zero = sha("probe challenge size");
    assert_eq!(
        announced,
        grant.challenge_on(&zero).unwrap().challenge_bytes().len()
    );
    let mut challenge = vec![0; announced];
    peer.read_exact(&mut challenge).unwrap();
    let prefix = b"ai-cockpit/rule-supervisor-workload/v1\0";
    let start = prefix.len() + zero.as_str().len();
    let channel: Digest = std::str::from_utf8(&challenge[start..start + zero.as_str().len()])
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(
        grant.challenge_on(&channel).unwrap().challenge_bytes(),
        challenge
    );
    let request = serde_json::to_vec(&serde_json::json!({
        "action": "publish", "review": receipt, "rules": std::str::from_utf8(VALID_DRAFT).unwrap()
    }))
    .unwrap();
    peer.write_all(&key.sign(&challenge).to_bytes()).unwrap();
    peer.write_all(
        &u32::try_from(channel.as_str().len() + request.len())
            .unwrap()
            .to_be_bytes(),
    )
    .unwrap();
    peer.write_all(channel.as_str().as_bytes()).unwrap();
    peer.write_all(&request).unwrap();
    peer.read_exact(&mut length).unwrap();
    let announced = usize::try_from(u32::from_be_bytes(length)).unwrap();
    assert!((1..=512).contains(&announced));
    let mut response = vec![0; announced];
    peer.read_exact(&mut response).unwrap();
    let facts: serde_json::Value = serde_json::from_slice(&response).unwrap();
    assert_eq!(facts["status"], "published");
    assert!(
        facts["revision"]
            .as_str()
            .unwrap()
            .parse::<Digest>()
            .is_ok()
    );
}

#[test]
#[ignore = "requires a disposable ordinary container with IPC-only mounts and no credentials"]
fn fixed_isolated_ordinary_denial_client() {
    for path in [
        "/fixture/runtime",
        "/fixture/authority",
        "/fixture/identity/publisher.private",
    ] {
        let error = fs::metadata(path).unwrap_err().kind();
        assert!(matches!(
            error,
            io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
        ));
    }
    let mut peer = UnixStream::connect(SOCKET).unwrap();
    peer.set_read_timeout(Some(DEADLINE)).unwrap();
    peer.set_write_timeout(Some(DEADLINE)).unwrap();
    let mut len = [0; 4];
    peer.read_exact(&mut len).unwrap();
    let announced = u32::from_be_bytes(len) as usize;
    assert!((1..=512).contains(&announced));
    let mut challenge = vec![0; announced];
    peer.read_exact(&mut challenge).unwrap();
    peer.write_all(&[0; 64]).unwrap();
    assert_eq!(peer.read(&mut [0]).unwrap(), 0);
}

#[test]
#[ignore = "initializes only an empty designated disposable server volume"]
fn fixed_isolated_bootstrap() {
    assert!(option_env!("COCKPIT_FIXTURE_GIT_BINARY").is_some());
    assert!(option_env!("COCKPIT_FIXTURE_GIT_DIGEST").is_some());
    let root = Path::new("/fixture/runtime");
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
    let binary = fixture_binary();
    let storage = root.join("synthetic.git");
    fs::create_dir(root.join("claims")).unwrap();
    assert!(
        call_with(
            &binary,
            root,
            &["init", "--bare", "-q", "synthetic.git"],
            b""
        )
        .status
        .success()
    );
    let store = Store {
        root: &storage,
        binary,
        endpoint: sha("fixed fixture endpoint"),
    };
    assert!(store.append(
        None,
        &State {
            epoch: 1,
            snapshot: sha("original authority"),
            active: None,
            publication: None
        }
    ));
}

#[test]
fn dropped_connection_proof_cannot_publish_on_a_fresh_connected_channel() {
    use ed25519_dalek::{Signer, SigningKey};

    let temp = tempfile::tempdir().unwrap();
    let storage = temp.path().join("synthetic.git");
    let binary = fixture_binary();
    assert!(
        call_with(
            &binary,
            temp.path(),
            &["init", "--bare", "-q", "synthetic.git"],
            b""
        )
        .status
        .success()
    );
    let claims = temp.path().join("claims");
    fs::create_dir(&claims).unwrap();
    let retained = Dir::open_ambient_dir(&claims, ambient_authority()).unwrap();
    let journal = RuntimeRuleAttemptJournal::new(&retained, &claims);
    let store = Store {
        root: &storage,
        binary,
        endpoint: sha("fixed fixture endpoint"),
    };
    let initial = State {
        epoch: 1,
        snapshot: sha("original authority"),
        active: None,
        publication: None,
    };
    assert!(store.append(None, &initial));
    let head = store.head();
    let binding = RuleChangeBinding {
        endpoint: store.endpoint.clone(),
        parent: None,
        product_policy: sha("fixed fixture policy"),
        candidate: Digest::sha256_bytes(VALID_DRAFT),
        authority: RuleAuthorityVersion {
            epoch: initial.epoch,
            snapshot: initial.snapshot,
        },
    };
    let key = SigningKey::from_bytes(&[29; 32]);
    let public = key.verifying_key();
    let challenge = |peer: &mut UnixStream| {
        peer.set_read_timeout(Some(DEADLINE)).unwrap();
        let mut size = [0; 4];
        peer.read_exact(&mut size).unwrap();
        let size = u32::from_be_bytes(size) as usize;
        assert!((1..=512).contains(&size));
        let mut challenge = vec![0; size];
        peer.read_exact(&mut challenge).unwrap();
        challenge
    };
    std::thread::scope(|scope| {
        let (server, mut client) = UnixStream::pair().unwrap();
        let first = scope.spawn(|| {
            serve_publisher(server, &store, binding.clone(), public.as_bytes(), &journal)
        });
        let first_challenge = challenge(&mut client);
        let old_signature = key.sign(&first_challenge).to_bytes();
        drop(client);
        assert_eq!(
            first.join().unwrap().unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );

        let (server, mut client) = UnixStream::pair().unwrap();
        let second = scope.spawn(|| {
            serve_publisher(server, &store, binding.clone(), public.as_bytes(), &journal)
        });
        let second_challenge = challenge(&mut client);
        assert_ne!(first_challenge, second_challenge);
        client.write_all(&old_signature).unwrap();
        assert_eq!(
            second.join().unwrap().unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    });
    assert_eq!(store.head(), head);
    assert_eq!(fs::read_dir(&claims).unwrap().count(), 0);
    assert!(!storage.join(format!("{REF}.lock")).exists());
}
