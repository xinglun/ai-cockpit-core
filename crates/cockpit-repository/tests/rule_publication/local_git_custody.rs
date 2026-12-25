use super::*;
use cap_std::{ambient_authority, fs::Dir};
use cockpit_repository::governance::rule_publication::runtime_port::{
    SupervisorAppend, SupervisorOriginalResult, SupervisorRulePublication, SupervisorRuleSink,
};
use cockpit_repository::governance::rule_publication::runtime_record::RuntimeRuleRecord;
use cockpit_repository::rule_runtime_attempt_journal::RuntimeRuleAttemptJournal;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

const RULES_PATH: &str = "rules.toml";
const RECEIPT_PATH: &str = "receipt.json";
const GOVERNANCE_AUTHORITY_REF: &str = "refs/ai-cockpit/governance/authority";
const GOVERNANCE_RULE_REF: &str = "refs/ai-cockpit/governance/rules";

fn call(root: &Path, args: &[&str], input: &[u8]) -> std::process::Output {
    call_with(Path::new("git"), root, args, input)
}

fn call_with(binary: &Path, root: &Path, args: &[&str], input: &[u8]) -> std::process::Output {
    let mut command = git_command(binary, root);
    let mut child = command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

fn git_command(binary: &Path, root: &Path) -> Command {
    let mut command = Command::new(binary);
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(key);
        }
    }
    command
        .arg("-C")
        .arg(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_NO_REPLACE_OBJECTS", "1");
    command
}

fn git(root: &Path, args: &[&str], input: &[u8]) -> String {
    let output = call(root, args, input);
    assert!(output.status.success(), "{args:?}: {:?}", output.stderr);
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn revision(oid: &str) -> Digest {
    sha(oid)
}

fn commit(root: &Path, tree: &str, message: &str) -> String {
    commit_with_parent(root, tree, message, None)
}

fn commit_with_parent(root: &Path, tree: &str, message: &str, parent: Option<&str>) -> String {
    let mut args = vec![
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "-c",
        "commit.gpgSign=false",
        "commit-tree",
        tree,
        "-m",
        message,
    ];
    if let Some(parent) = parent {
        args.extend(["-p", parent]);
    }
    git(root, &args, b"")
}

struct LocalCustody<'a> {
    storage: &'a Path,
    reviewed: &'a RuleChangeBinding,
    receipt: &'a Digest,
    authorized_oid: &'a str,
    replace_authority_after_observation: Option<&'a str>,
    lose_reply: bool,
    withhold_receipts: bool,
    appended: bool,
}

impl LocalCustody<'_> {
    fn read_ref(&self, name: &str) -> Option<String> {
        let result = call(
            self.storage,
            &["show-ref", "--verify", "--quiet", name],
            b"",
        );
        match result.status.code() {
            Some(0) => Some(git(self.storage, &["rev-parse", name], b"")),
            Some(1) => None,
            other => panic!("unexpected ref observation {other:?}"),
        }
    }
}

impl SupervisorRuleSink for LocalCustody<'_> {
    fn observe_current_review(
        &mut self,
        _: &RulePublicationRequest<'_>,
    ) -> Option<RulePrecommitObservation> {
        let authority = self.read_ref(GOVERNANCE_AUTHORITY_REF)?;
        if authority != self.authorized_oid {
            return None;
        }
        let state = self
            .read_ref(GOVERNANCE_RULE_REF)
            .map_or(RuleWriteState::NeverPublished, |oid| {
                RuleWriteState::Published(revision(&oid))
            });
        let observation = RulePrecommitObservation {
            facts: RuleWriteFacts {
                endpoint: self.reviewed.endpoint.clone(),
                state,
                product_policy: self.reviewed.product_policy.clone(),
                candidate: self.reviewed.candidate.clone(),
                authority: RuleAuthorityVersion {
                    epoch: self.reviewed.authority.epoch,
                    snapshot: revision(&authority),
                },
                evidence: VerificationEvidence::Verified,
            },
            review_digest: self.receipt.clone(),
        };
        Some(observation)
    }

    fn append_if_current(
        &mut self,
        expected: &RulePrecommitObservation,
        record: &RuntimeRuleRecord,
        rules: &[u8],
    ) -> SupervisorAppend {
        if expected.facts.authority.snapshot != revision(self.authorized_oid) {
            return SupervisorAppend::Refused(RuleChangeBlock::AuthorityChanged);
        }
        let rule_blob = git(self.storage, &["hash-object", "-w", "--stdin"], rules);
        let receipt_blob = git(
            self.storage,
            &["hash-object", "-w", "--stdin"],
            &record.encode().unwrap(),
        );
        let tree = git(
            self.storage,
            &["mktree"],
            format!("100644 blob {receipt_blob}\t{RECEIPT_PATH}\n100644 blob {rule_blob}\t{RULES_PATH}\n").as_bytes(),
        );
        let previous = self.read_ref(GOVERNANCE_RULE_REF);
        let previous_state = previous
            .as_deref()
            .map_or(RuleWriteState::NeverPublished, |oid| {
                RuleWriteState::Published(revision(oid))
            });
        if previous_state != expected.facts.state {
            return SupervisorAppend::Refused(RuleChangeBlock::ActiveParentChanged);
        }
        let next = commit_with_parent(
            self.storage,
            &tree,
            "activate exact reviewed rules and receipt",
            previous.as_deref(),
        );
        if let Some(new_authority) = self.replace_authority_after_observation.take() {
            git(
                self.storage,
                &[
                    "update-ref",
                    GOVERNANCE_AUTHORITY_REF,
                    new_authority,
                    self.authorized_oid,
                ],
                b"",
            );
        }
        let set_rule = previous.map_or_else(
            || format!("create {GOVERNANCE_RULE_REF} {next}"),
            |previous| format!("update {GOVERNANCE_RULE_REF} {next} {previous}"),
        );
        let transaction = format!(
            "start\noption no-deref\nverify {GOVERNANCE_AUTHORITY_REF} {}\noption no-deref\n{set_rule}\nprepare\ncommit\n",
            self.authorized_oid,
        );
        let updated = call(
            self.storage,
            &["update-ref", "--stdin"],
            transaction.as_bytes(),
        );
        if !updated.status.success() {
            if self.read_ref(GOVERNANCE_AUTHORITY_REF).as_deref() != Some(self.authorized_oid) {
                return SupervisorAppend::Refused(RuleChangeBlock::AuthorityChanged);
            }
            return SupervisorAppend::Unknown;
        }
        self.appended = true;
        if self.lose_reply {
            SupervisorAppend::Unknown
        } else {
            SupervisorAppend::Acknowledged
        }
    }

    fn inspect_original(&self, operation: &Digest) -> SupervisorOriginalResult {
        if self.withhold_receipts && self.appended {
            return SupervisorOriginalResult::Absent;
        }
        if let Some(current) = self.read_ref(GOVERNANCE_RULE_REF) {
            let history = git(
                self.storage,
                &[
                    "log",
                    "--first-parent",
                    "--max-count=16",
                    "--format=%H",
                    &current,
                ],
                b"",
            );
            for oid in history.lines() {
                let value = |entry| call(self.storage, &["show", &format!("{oid}:{entry}")], b"");
                let receipt = value(RECEIPT_PATH);
                let rules = value(RULES_PATH);
                if receipt.status.success()
                    && rules.status.success()
                    && RuntimeRuleRecord::decode_bound(&receipt.stdout, &rules.stdout, operation)
                        .is_some()
                {
                    return SupervisorOriginalResult::Published {
                        revision: revision(oid),
                        record: receipt.stdout,
                        rules: rules.stdout,
                    };
                }
            }
        }
        SupervisorOriginalResult::Absent
    }
}

#[test]
fn local_git_effect_is_custody_bound_and_original_receipt_survives_reopen() {
    for drift in [false, true] {
        let fixture = tempfile::tempdir().unwrap();
        let storage = fixture.path().join("authority.git");
        let claims = fixture.path().join("claims");
        fs::create_dir(&storage).unwrap();
        fs::create_dir(&claims).unwrap();
        let supplied_private = Dir::open_ambient_dir(&claims, ambient_authority()).unwrap();
        let journal = RuntimeRuleAttemptJournal::new(&supplied_private, &claims);
        git(&storage, &["init", "--bare", "-q"], b"");
        let empty = git(&storage, &["mktree"], b"");
        let authority = commit(&storage, &empty, "reviewed authority");
        let replacement = commit(&storage, &empty, "rotated authority");
        git(
            &storage,
            &["update-ref", GOVERNANCE_AUTHORITY_REF, &authority],
            b"",
        );
        let reviewed = RuleChangeBinding {
            endpoint: sha("test-only fixture endpoint"),
            parent: None,
            product_policy: sha("fixture policy"),
            candidate: Digest::sha256_bytes(VALID_DRAFT),
            authority: RuleAuthorityVersion {
                epoch: 1,
                snapshot: revision(&authority),
            },
        };
        let receipt = sha("independently provisioned review");
        let make_port = || LocalCustody {
            storage: &storage,
            reviewed: &reviewed,
            receipt: &receipt,
            authorized_oid: &authority,
            replace_authority_after_observation: None,
            lose_reply: false,
            withhold_receipts: false,
            appended: false,
        };
        let mut port = make_port();
        let wrong = sha("different receipt");
        let wrong_request = RulePublicationRequest {
            reviewed: &reviewed,
            review_digest: &wrong,
            rules: VALID_DRAFT,
        };
        assert_eq!(
            publish_project_rules(
                &mut SupervisorRulePublication::new(&journal, &mut port),
                &wrong_request
            ),
            PublicationResult::Blocked(RuleChangeBlock::ReviewChanged)
        );
        assert_eq!(port.read_ref(GOVERNANCE_RULE_REF), None);
        assert_eq!(fs::read_dir(&claims).unwrap().count(), 0);
        let request = RulePublicationRequest {
            reviewed: &reviewed,
            review_digest: &receipt,
            rules: VALID_DRAFT,
        };
        port.lose_reply = true;
        port.replace_authority_after_observation = drift.then_some(replacement.as_str());
        let first = publish_project_rules(
            &mut SupervisorRulePublication::new(&journal, &mut port),
            &request,
        );
        if drift {
            assert_eq!(
                first,
                PublicationResult::Blocked(RuleChangeBlock::AuthorityChanged)
            );
            assert_eq!(port.read_ref(GOVERNANCE_RULE_REF), None);
            assert_eq!(
                port.read_ref(GOVERNANCE_AUTHORITY_REF).as_deref(),
                Some(replacement.as_str())
            );
            continue;
        }

        assert_eq!(first, PublicationResult::AwaitingObservation);
        let mut reopened = make_port();
        let oid = reopened.read_ref(GOVERNANCE_RULE_REF).unwrap();
        let active = call(&storage, &["show", &format!("{oid}:{RULES_PATH}")], b"");
        assert!(active.status.success());
        assert_eq!(active.stdout, VALID_DRAFT);
        let receipt_object = call(&storage, &["show", &format!("{oid}:{RECEIPT_PATH}")], b"");
        assert!(receipt_object.status.success());
        let claim = fs::read_dir(&claims).unwrap().next().unwrap().unwrap();
        let operation = format!(
            "sha256:{}",
            claim
                .file_name()
                .to_str()
                .unwrap()
                .strip_suffix(".attempt")
                .unwrap()
        )
        .parse::<Digest>()
        .unwrap();
        assert!(
            RuntimeRuleRecord::decode_bound(&receipt_object.stdout, VALID_DRAFT, &operation)
                .is_some()
        );
        assert!(
            RuntimeRuleRecord::decode_bound(
                &receipt_object.stdout,
                VALID_DRAFT,
                &sha("not this operation")
            )
            .is_none()
        );
        assert!(
            RuntimeRuleRecord::decode_bound(
                &receipt_object.stdout,
                b"schema_version = 1\nrules = []\n",
                &operation
            )
            .is_none()
        );
        let mut substituted: serde_json::Value =
            serde_json::from_slice(&receipt_object.stdout).unwrap();
        substituted["authoritySnapshot"] =
            serde_json::to_value(sha("wrong authority lineage")).unwrap();
        assert!(
            RuntimeRuleRecord::decode_bound(
                &serde_json::to_vec(&substituted).unwrap(),
                VALID_DRAFT,
                &operation
            )
            .is_none()
        );
        assert_eq!(
            inspect_rule_publication(
                &mut SupervisorRulePublication::new(&journal, &mut reopened),
                &request
            ),
            PublicationResult::Published(revision(&oid))
        );
        assert_eq!(
            publish_project_rules(
                &mut SupervisorRulePublication::new(&journal, &mut reopened),
                &request
            ),
            PublicationResult::Published(revision(&oid))
        );
        assert_eq!(reopened.read_ref(GOVERNANCE_RULE_REF), Some(oid.clone()));
        assert_eq!(fs::read_dir(&claims).unwrap().count(), 1);

        let successor_bytes = b"schema_version = 1\nrules = []\n";
        let next_reviewed = RuleChangeBinding {
            parent: Some(revision(&oid)),
            candidate: Digest::sha256_bytes(successor_bytes),
            ..reviewed.clone()
        };
        let next_receipt = sha("independent successor review");
        let next_request = RulePublicationRequest {
            reviewed: &next_reviewed,
            review_digest: &next_receipt,
            rules: successor_bytes,
        };
        let mut next_port = LocalCustody {
            reviewed: &next_reviewed,
            receipt: &next_receipt,
            withhold_receipts: true,
            ..make_port()
        };
        let published = publish_project_rules(
            &mut SupervisorRulePublication::new(&journal, &mut next_port),
            &next_request,
        );
        let next = next_port.read_ref(GOVERNANCE_RULE_REF).unwrap();
        assert_ne!(next, oid);
        assert_eq!(published, PublicationResult::AwaitingObservation);
        next_port.withhold_receipts = false;
        assert_eq!(
            publish_project_rules(
                &mut SupervisorRulePublication::new(&journal, &mut next_port),
                &next_request,
            ),
            PublicationResult::Published(revision(&next))
        );
        assert_eq!(
            next_port.read_ref(GOVERNANCE_RULE_REF).as_deref(),
            Some(next.as_str())
        );
        assert_eq!(git(&storage, &["rev-parse", &format!("{next}^")], b""), oid);
        assert_eq!(
            inspect_rule_publication(
                &mut SupervisorRulePublication::new(&journal, &mut reopened),
                &request
            ),
            PublicationResult::Published(revision(&oid))
        );
        assert_eq!(fs::read_dir(&claims).unwrap().count(), 2);
    }
}

#[path = "local_git_custody/one_state.rs"]
mod one_state;
