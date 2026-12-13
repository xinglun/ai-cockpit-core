#![cfg(unix)]

use super::*;
use cockpit_core::governance::protected_host_write::{
    ProtectedHostActorFacts, ProtectedHostWriteFacts, compare_at_protected_host_update,
};

use cockpit_repository::governance::rule_publication::supervisor_entry::{
    AuthenticatedRuleSupervisorSession, RuleRevocationOutcome, RuleSupervisorResult,
    RuleSupervisorRevocationPort, VerifiedOriginalRulePublication, VerifiedRulePublicationReview,
    VerifiedRuleRevocation, dispatch_rule_supervisor,
};

const REF: &str = "refs/ai-cockpit/fixture/runtime-state";

#[derive(serde::Serialize, serde::Deserialize)]
struct State {
    epoch: u64,
    snapshot: Digest,
    active: Option<Digest>,
    publication: Option<(Vec<u8>, Vec<u8>)>,
}

struct Store<'a> {
    root: &'a Path,
    binary: std::path::PathBuf,
    endpoint: Digest,
}

impl Store<'_> {
    fn call(&self, args: &[&str], input: &[u8]) -> std::process::Output {
        call_with(&self.binary, self.root, args, input)
    }

    fn git(&self, args: &[&str], input: &[u8]) -> String {
        let result = self.call(args, input);
        assert!(result.status.success(), "{args:?}: {:?}", result.stderr);
        String::from_utf8(result.stdout).unwrap().trim().to_owned()
    }

    fn read(&self, oid: &str) -> State {
        serde_json::from_str(&self.git(&["show", &format!("{oid}:state.json")], b"")).unwrap()
    }

    fn head(&self) -> String {
        assert_eq!(
            self.call(&["symbolic-ref", "--quiet", REF], b"")
                .status
                .code(),
            Some(1)
        );
        self.git(&["rev-parse", "--verify", REF], b"")
    }

    fn commit_prepared(&self, update: &str, check_locked: impl FnOnce() -> bool) -> bool {
        use std::{
            io::{BufRead, BufReader, Read},
            sync::mpsc,
            time::Duration,
        };
        const READY: &[u8] = b"start: ok\nprepare: ok\n";
        const READY_CRLF: &[u8] = b"start: ok\r\nprepare: ok\r\n";
        let format = self.git(&["rev-parse", "--show-ref-format"], b"");
        assert_eq!(
            format,
            "files",
            "one-state fixture requires the files ref backend before preparing ({})",
            self.binary.display()
        );
        struct Transaction(std::process::Child);
        impl Drop for Transaction {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let mut transaction = Transaction(
            git_command(&self.binary, self.root)
                .args(["update-ref", "--no-deref", "--stdin"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let mut input = transaction.0.stdin.take().unwrap();
        if write!(input, "start\n{update}prepare\n").is_err() || input.flush().is_err() {
            return false;
        }
        let mut output = transaction.0.stdout.take().unwrap();
        let (send, recv) = mpsc::sync_channel(1);
        let reader = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let mut bounded = BufReader::new((&mut output).take(READY_CRLF.len() as u64));
            let _ = bounded.read_until(b'\n', &mut bytes);
            let _ = bounded.read_until(b'\n', &mut bytes);
            let _ = send.send((bytes, output));
        });
        let Ok((ready, _output)) = recv.recv_timeout(Duration::from_secs(5)) else {
            drop(transaction);
            let _ = reader.join();
            panic!("one-state Git fixture did not acknowledge prepare before its deadline");
        };
        let _ = reader.join();
        if !matches!(ready.as_slice(), READY | READY_CRLF) {
            eprintln!("one-state Git fixture did not acknowledge prepare: {ready:?}");
            return false;
        }
        assert!(
            self.root.join(format!("{REF}.lock")).is_file(),
            "one-state Git fixture acknowledged prepare without holding the ref lock"
        );
        let kind = self.call(&["symbolic-ref", "--quiet", "--no-recurse", REF], b"");
        if kind.status.code() != Some(1) || !kind.stdout.is_empty() || !kind.stderr.is_empty() {
            let _ = input.write_all(b"abort\n");
            drop(input);
            let _ = transaction.0.wait();
            assert!(
                kind.status.success() && !kind.stdout.is_empty() && kind.stderr.is_empty(),
                "one-state Git fixture could not observe the locked ref kind (status {:?}, stderr bytes {})",
                kind.status.code(),
                kind.stderr.len()
            );
            return false;
        }
        if !check_locked() {
            let _ = input.write_all(b"abort\n");
            drop(input);
            let _ = transaction.0.wait();
            return false;
        }
        if input.write_all(b"commit\n").is_err() {
            return false;
        }
        drop(input);
        transaction.0.wait().is_ok_and(|child| child.success())
    }

    fn append(&self, parent: Option<&str>, state: &State) -> bool {
        self.append_checked(parent, state, || true)
    }

    fn append_checked(
        &self,
        parent: Option<&str>,
        state: &State,
        check_locked: impl FnOnce() -> bool,
    ) -> bool {
        let blob = self.git(
            &["hash-object", "-w", "--stdin"],
            &serde_json::to_vec(state).unwrap(),
        );
        let tree = self.git(
            &["mktree"],
            format!("100644 blob {blob}\tstate.json\n").as_bytes(),
        );
        let next = {
            let mut args = vec![
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgSign=false",
                "commit-tree",
                &tree,
                "-m",
                "fixture state",
            ];
            if let Some(parent) = parent {
                args.extend(["-p", parent]);
            }
            self.git(&args, b"")
        };
        let transaction = parent.map_or_else(
            || format!("create {REF} {next}\n"),
            |head| format!("update {REF} {next} {head}\n"),
        );
        if parent.is_none() {
            return self
                .call(
                    &["update-ref", "--no-deref", "--stdin"],
                    transaction.as_bytes(),
                )
                .status
                .success();
        }
        self.commit_prepared(&transaction, check_locked)
    }
}

struct Sink<'a> {
    store: &'a Store<'a>,
    proof: Digest,
    head: Option<String>,
    actor: Digest,
}

impl SupervisorRuleSink for Sink<'_> {
    fn observe_current_review(
        &mut self,
        request: &RulePublicationRequest<'_>,
    ) -> Option<RulePrecommitObservation> {
        let head = self.store.head();
        let state = self.store.read(&head);
        self.head = Some(head);
        Some(RulePrecommitObservation {
            facts: RuleWriteFacts {
                endpoint: self.store.endpoint.clone(),
                state: state
                    .active
                    .map_or(RuleWriteState::NeverPublished, RuleWriteState::Published),
                product_policy: sha("fixed fixture policy"),
                candidate: request.reviewed.candidate.clone(),
                authority: RuleAuthorityVersion {
                    epoch: state.epoch,
                    snapshot: state.snapshot,
                },
                evidence: VerificationEvidence::Verified,
            },
            review_digest: self.proof.clone(),
        })
    }

    fn append_if_current(
        &mut self,
        expected: &RulePrecommitObservation,
        record: &RuntimeRuleRecord,
        rules: &[u8],
    ) -> SupervisorAppend {
        let Some(head) = self.head.take() else {
            return SupervisorAppend::Unknown;
        };
        let mut state = self.store.read(&head);
        let bytes = record.encode().unwrap();
        state.active = Some(Digest::sha256_bytes(&bytes));
        state.publication = Some((bytes, rules.to_vec()));
        let executor = sha("registered protected executor");
        let ordinary = sha("registered regular actor");
        let old_expected = match &expected.facts.state {
            RuleWriteState::NeverPublished => None,
            RuleWriteState::Published(revision) => Some(revision),
            RuleWriteState::Unknown => return SupervisorAppend::Unknown,
        };
        let binding = ProtectedHostWriteFacts {
            endpoint: &expected.facts.endpoint,
            authority: &expected.facts.authority,
            previous_rule: old_expected,
        };
        let allowed = std::cell::Cell::new(None);
        if self.store.append_checked(Some(&head), &state, || {
            let frozen = self.store.read(&head);
            let authority = RuleAuthorityVersion {
                epoch: frozen.epoch,
                snapshot: frozen.snapshot,
            };
            let current = ProtectedHostWriteFacts {
                endpoint: &self.store.endpoint,
                authority: &authority,
                previous_rule: frozen.active.as_ref(),
            };
            let accepted = compare_at_protected_host_update(
                binding,
                current,
                ProtectedHostActorFacts {
                    current_actor: &self.actor,
                    provisioned_executor: &executor,
                    ordinary_actor: &ordinary,
                },
            );
            allowed.set(Some(accepted));
            accepted
        }) {
            SupervisorAppend::Acknowledged
        } else if allowed.get() == Some(false) {
            SupervisorAppend::Refused(cockpit_core::governance::governance_rule_change::RuleChangeBlock::EvidenceUnverified)
        } else {
            SupervisorAppend::Unknown
        }
    }

    fn inspect_original(&self, operation: &Digest) -> SupervisorOriginalResult {
        let head = self.store.head();
        let history = self.store.git(
            &[
                "log",
                "--first-parent",
                "--max-count=16",
                "--format=%H",
                &head,
            ],
            b"",
        );
        for oid in history.lines() {
            let state = self.store.read(oid);
            if let (Some(revision), Some((record, rules))) = (state.active, state.publication)
                && revision == Digest::sha256_bytes(&record)
                && RuntimeRuleRecord::decode_bound(&record, &rules, operation).is_some()
            {
                return SupervisorOriginalResult::Published {
                    revision,
                    record,
                    rules,
                };
            }
        }
        SupervisorOriginalResult::Absent
    }
}

struct Revoker<'a>(&'a Store<'a>);

impl RuleSupervisorRevocationPort for Revoker<'_> {
    fn revoke_if_current(&mut self, approved: &VerifiedRuleRevocation) -> RuleRevocationOutcome {
        let head = self.0.head();
        let mut state = self.0.read(&head);
        if approved.endpoint != self.0.endpoint
            || approved.expected.epoch != state.epoch
            || approved.expected.snapshot != state.snapshot
        {
            return RuleRevocationOutcome::Denied;
        }
        let Some(epoch) = state.epoch.checked_add(1) else {
            return RuleRevocationOutcome::Denied;
        };
        state.epoch = epoch;
        state.snapshot = sha(&head);
        state.publication = None;
        if self.0.append(Some(&head), &state) {
            RuleRevocationOutcome::Recorded
        } else {
            RuleRevocationOutcome::AwaitingObservation
        }
    }
}

enum Grant {
    #[cfg(not(unix))]
    Publish(VerifiedRulePublicationReview),
    Observe(VerifiedOriginalRulePublication),
    Revoke(VerifiedRuleRevocation),
}

impl AuthenticatedRuleSupervisorSession for Grant {
    fn authorize_publication(&self, _: &Digest) -> Option<VerifiedRulePublicationReview> {
        match self {
            #[cfg(not(unix))]
            Self::Publish(review) => Some(review.clone()),
            _ => None,
        }
    }

    fn authorize_inspection(&self, _: &Digest) -> Option<VerifiedOriginalRulePublication> {
        match self {
            Self::Observe(original) => Some(original.clone()),
            _ => None,
        }
    }

    fn authorize_revocation(&self, _: &RuleAuthorityVersion) -> Option<VerifiedRuleRevocation> {
        match self {
            Self::Revoke(verified) => Some(verified.clone()),
            _ => None,
        }
    }
}

#[cfg(unix)]
fn fixture_binary() -> std::path::PathBuf {
    match (
        option_env!("COCKPIT_FIXTURE_GIT_BINARY"),
        option_env!("COCKPIT_FIXTURE_GIT_DIGEST"),
    ) {
        (Some(path), Some(expected)) => {
            let path = Path::new(path);
            assert!(path.is_absolute());
            let binary = path.canonicalize().unwrap();
            assert_eq!(
                Digest::sha256_bytes(&fs::read(&binary).unwrap()).as_str(),
                expected
            );
            binary
        }
        (None, None) => std::env::split_paths(&std::env::var_os("PATH").expect("native test PATH"))
            .map(|dir| dir.join("git"))
            .filter(|candidate| candidate.is_absolute() && candidate.is_file())
            .find_map(|candidate| candidate.canonicalize().ok())
            .expect("one-state fixture requires an absolute native Git executable on PATH"),
        _ => panic!("one-state fixture Git override requires both an absolute path and its digest"),
    }
}

#[cfg(unix)]
#[test]
fn one_state_ref_revocation_preserves_the_active_rule_and_original_receipt() {
    let fixture = tempfile::tempdir().unwrap();
    let storage = fixture.path().join("remote.git");
    let claims = fixture.path().join("claims");
    fs::create_dir_all(&claims).unwrap();
    let journal_dir = Dir::open_ambient_dir(&claims, ambient_authority()).unwrap();
    let journal = RuntimeRuleAttemptJournal::new(&journal_dir, &claims);
    let binary = fixture_binary();
    assert!(
        call_with(
            &binary,
            fixture.path(),
            &["init", "--bare", "--ref-format=files", "-q", "remote.git"],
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
    let initial = State {
        epoch: 1,
        snapshot: sha("original authority"),
        active: None,
        publication: None,
    };
    assert!(store.append(None, &initial));
    let preflight_head = store.head();
    let registry = RuleAuthorityVersion {
        epoch: initial.epoch,
        snapshot: initial.snapshot.clone(),
    };
    let expected = ProtectedHostWriteFacts {
        endpoint: &store.endpoint,
        authority: &registry,
        previous_rule: None,
    };
    let executor = sha("registered protected executor");
    let ordinary = sha("registered regular actor");
    let stale = sha("missing old rule");
    for (actor, old, epoch) in [
        (&ordinary, None, registry.epoch),
        (&executor, Some(&stale), registry.epoch),
        (&executor, None, registry.epoch + 1),
    ] {
        let observed = std::cell::Cell::new(false);
        assert!(!store.append_checked(Some(&preflight_head), &initial, || {
            assert!(store.root.join(format!("{REF}.lock")).is_file());
            observed.set(true);
            let supplied = RuleAuthorityVersion {
                epoch,
                snapshot: registry.snapshot.clone(),
            };
            compare_at_protected_host_update(
                ProtectedHostWriteFacts {
                    authority: &supplied,
                    previous_rule: old,
                    ..expected
                },
                expected,
                ProtectedHostActorFacts {
                    current_actor: actor,
                    provisioned_executor: &executor,
                    ordinary_actor: &ordinary,
                },
            )
        }));
        assert!(observed.get());
        assert_eq!(store.head(), preflight_head);
    }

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
    let receipt = sha("fixed fixture review");
    let request = RulePublicationRequest {
        reviewed: &binding,
        review_digest: &receipt,
        rules: VALID_DRAFT,
    };
    let mut sink = Sink {
        store: &store,
        proof: receipt.clone(),
        head: None,
        actor: sha("registered protected executor"),
    };
    let original = VerifiedRulePublicationReview {
        binding: binding.clone(),
        digest: receipt.clone(),
    };
    let publish = serde_json::to_vec(&serde_json::json!({
        "action": "publish", "review": receipt, "rules": std::str::from_utf8(VALID_DRAFT).unwrap()
    }))
    .unwrap();
    let revoke = serde_json::to_vec(&serde_json::json!({
        "action": "revoke", "expected_epoch": binding.authority.epoch,
        "expected_snapshot": binding.authority.snapshot
    }))
    .unwrap();
    let mut revoker = Revoker(&store);
    #[cfg(unix)]
    let active = {
        use cockpit_repository::rule_supervisor_grants::ProvisionedRuleAction::Publish;
        let response = signed_command(
            &store.endpoint,
            11,
            Publish(original.clone()),
            &sha("local distinct publisher channel"),
            &publish,
            &mut SupervisorRulePublication::new(&journal, &mut sink),
            &mut revoker,
        );
        assert_eq!(response["status"], "published");
        response["revision"]
            .as_str()
            .unwrap()
            .parse::<Digest>()
            .unwrap()
    };
    #[cfg(not(unix))]
    let RuleSupervisorResult::Publication(PublicationResult::Published(active)) =
        dispatch_rule_supervisor(
            &publish,
            Some(&Grant::Publish(original.clone())),
            &mut SupervisorRulePublication::new(&journal, &mut sink),
            &mut revoker,
        )
    else {
        panic!("fixture publish")
    };
    let before = store.head();
    assert_eq!(store.read(&before).active, Some(active.clone()));
    let revocation = VerifiedRuleRevocation {
        endpoint: store.endpoint.clone(),
        expected: binding.authority.clone(),
    };
    let other = Grant::Revoke(VerifiedRuleRevocation {
        endpoint: sha("wrong endpoint"),
        ..revocation.clone()
    });
    assert_eq!(
        dispatch_rule_supervisor(
            &revoke,
            Some(&other),
            &mut SupervisorRulePublication::new(&journal, &mut sink),
            &mut revoker
        ),
        RuleSupervisorResult::Revocation(RuleRevocationOutcome::Denied)
    );
    assert_eq!(store.head(), before);
    #[cfg(unix)]
    assert_eq!(
        signed_command(
            &store.endpoint,
            12,
            cockpit_repository::rule_supervisor_grants::ProvisionedRuleAction::Revoke(revocation),
            &sha("local distinct revoker channel"),
            &revoke,
            &mut SupervisorRulePublication::new(&journal, &mut sink),
            &mut revoker,
        )["status"],
        "revoked"
    );
    #[cfg(not(unix))]
    assert_eq!(
        dispatch_rule_supervisor(
            &revoke,
            Some(&Grant::Revoke(revocation)),
            &mut SupervisorRulePublication::new(&journal, &mut sink),
            &mut revoker
        ),
        RuleSupervisorResult::Revocation(RuleRevocationOutcome::Recorded)
    );
    let after = store.head();
    assert_ne!(before, after);
    let current = store.read(&after);
    assert_eq!(current.active, Some(active.clone()));
    assert_eq!(current.epoch, 2);
    let stale = RuleChangeBinding {
        parent: Some(active.clone()),
        ..binding.clone()
    };
    let stale_request = RulePublicationRequest {
        reviewed: &stale,
        ..request
    };
    assert_eq!(
        publish_project_rules(
            &mut SupervisorRulePublication::new(&journal, &mut sink),
            &stale_request
        ),
        PublicationResult::Blocked(RuleChangeBlock::AuthorityChanged)
    );
    assert!(!store.append(Some(&before), &current));
    let claim = fs::read_dir(&claims).unwrap().next().unwrap().unwrap();
    let file = claim.file_name();
    let operation = format!(
        "sha256:{}",
        file.to_str().unwrap().strip_suffix(".attempt").unwrap()
    );
    let inspect = serde_json::to_vec(&serde_json::json!({
        "action": "inspect", "operation": operation
    }))
    .unwrap();
    let observer = Grant::Observe(VerifiedOriginalRulePublication {
        review: original,
        rules: VALID_DRAFT.to_vec(),
    });
    let mut reopened = Sink {
        store: &store,
        actor: sha("registered protected executor"),
        proof: receipt,
        head: None,
    };
    let mut view = SupervisorRulePublication::new(&journal, &mut reopened);
    assert_eq!(
        dispatch_rule_supervisor(&publish, Some(&observer), &mut view, &mut revoker),
        RuleSupervisorResult::AuthorizationUnavailable
    );
    assert_eq!(
        dispatch_rule_supervisor(&inspect, Some(&observer), &mut view, &mut revoker),
        RuleSupervisorResult::Inspection(PublicationResult::Published(active))
    );
    #[cfg(unix)]
    if let Grant::Observe(original) = observer {
        let operation = operation.parse::<Digest>().unwrap();
        let response = signed_command(
            &store.endpoint,
            13,
            cockpit_repository::rule_supervisor_grants::ProvisionedRuleAction::Inspect {
                operation,
                original,
            },
            &sha("local distinct observer channel"),
            &inspect,
            &mut view,
            &mut revoker,
        );
        assert_eq!(response["status"], "original_publication_observed");
    }
    assert_eq!(store.head(), after);
    let alias = "refs/ai-cockpit/fixture/immutable-observer";
    store.git(&["update-ref", alias, &after], b"");
    store.git(&["symbolic-ref", REF, alias], b"");
    assert!(!store.append(Some(&after), &current));
    assert_eq!(store.git(&["symbolic-ref", REF], b""), alias);
    assert_eq!(store.git(&["rev-parse", "--verify", alias], b""), after);
    assert!(!store.root.join(format!("{REF}.lock")).exists());
}

#[cfg(unix)]
fn signed_command(
    endpoint: &Digest,
    key_seed: u8,
    action: cockpit_repository::rule_supervisor_grants::ProvisionedRuleAction,
    channel: &Digest,
    bytes: &[u8],
    publication: &mut impl RulePublicationPort,
    revocation: &mut impl RuleSupervisorRevocationPort,
) -> serde_json::Value {
    use cockpit_repository::rule_supervisor_grants::ProvisionedRuleGrant;
    use ed25519_dalek::{Signer, SigningKey};
    use std::{io::Read, os::unix::net::UnixStream, time::Duration};
    let key = SigningKey::from_bytes(&[key_seed; 32]);
    let grant = ProvisionedRuleGrant::new(endpoint.clone(), key.verifying_key().as_bytes(), action)
        .unwrap();
    let pending = grant.challenge_on(channel).unwrap();
    let signature = key.sign(&pending.challenge_bytes()).to_bytes();
    let authenticated = pending.authenticate(&signature).unwrap();
    let (server, mut peer) = UnixStream::pair().unwrap();
    let length = u32::try_from(channel.as_str().len() + bytes.len()).unwrap();
    peer.write_all(&length.to_be_bytes()).unwrap();
    peer.write_all(channel.as_str().as_bytes()).unwrap();
    peer.write_all(bytes).unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    authenticated
        .serve_one_connected(server, Duration::from_secs(2), publication, revocation)
        .unwrap();
    let mut response = Vec::new();
    peer.read_to_end(&mut response).unwrap();
    let length = u32::from_be_bytes(response[..4].try_into().unwrap()) as usize;
    assert_eq!(length, response.len() - 4);
    serde_json::from_slice(&response[4..]).unwrap()
}

#[path = "pilot_worker.rs"]
mod pilot_worker;

#[path = "restart_cases.rs"]
mod restart_cases;
