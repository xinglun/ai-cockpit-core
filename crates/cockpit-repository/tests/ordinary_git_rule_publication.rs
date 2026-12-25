use cap_std::{ambient_authority, fs::Dir};
use cockpit_core::{
    Digest,
    governance::governance_rule_change::{
        RuleAuthorityVersion, RuleChangeBinding, RuleChangeBlock, RuleWriteFacts, RuleWriteState,
        VerificationEvidence,
    },
};
use cockpit_repository::governance::rule_publication::{
    PublicationResult, RulePrecommitObservation, RulePublicationRequest,
    ordinary_git::{
        CommittedRuleCandidate, NormalGitRuleIo, ObservedStagedRule, OrdinaryRulePush,
        OrdinaryRuleTarget, RemoteRuleBase, inspect_normal_git_rule, submit_normal_git_rule,
    },
    runtime_port::SupervisorOriginalResult,
};
use cockpit_repository::rule_runtime_attempt_journal::RuntimeRuleAttemptJournal;
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    process::Command,
};

const DRAFT: &[u8] = b"schema_version = 1\nrules = []\n";
const PRIOR: &[u8] = b"schema_version = 1\nrules = []\n\n";
const RULE_PATH: &str = ".ai/governance/rules.toml";
fn d(bytes: &[u8]) -> Digest {
    Digest::sha256_bytes(bytes)
}
fn command(repo: &Path, args: &[&str]) -> std::process::Output {
    let mut git = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            git.env_remove(key);
        }
    }
    git.env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .args(args)
        .current_dir(repo)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap()
}
fn git(repo: &Path, args: &[&str]) -> String {
    let out = command(repo, args);
    assert!(out.status.success(), "{args:?}: {:?}", out.stderr);
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}
struct Fixture<'a> {
    local: PathBuf,
    remote: PathBuf,
    base_oid: String,
    review: RulePrecommitObservation,
    tree: Digest,
    proof: bool,
    commits: &'a Cell<usize>,
    pushes: &'a Cell<usize>,
    lost_reply: bool,
    change_at_commit: bool,
    rewind_at_commit: Option<String>,
    target: OrdinaryRuleTarget,
    retarget_at_commit: bool,
    change_ref_at_commit: bool,
    acknowledge_without_update: bool,
}
impl Fixture<'_> {
    fn remote_oid(&self) -> String {
        git(&self.remote, &["rev-parse", "refs/heads/main"])
    }
}
impl NormalGitRuleIo for Fixture<'_> {
    fn current_review(
        &mut self,
        _request: &RulePublicationRequest<'_>,
    ) -> Option<ObservedStagedRule> {
        if !self.proof {
            return None;
        }
        let exact_rule_only = git(&self.local, &["diff", "--cached", "--name-only"]) == RULE_PATH;
        let rules = command(&self.local, &["show", ":.ai/governance/rules.toml"]);
        assert!(rules.status.success());
        let tree = d(git(&self.local, &["write-tree"]).as_bytes());
        let mut review = self.review.clone();
        review.facts.candidate = d(&rules.stdout);
        Some(ObservedStagedRule {
            review,
            approved_tree: self.tree.clone(),
            approved_target: self.target.clone(),
            approved_remote_tip: self.base_oid.clone(),
            observed_tree: tree,
            exact_rule_only,
        })
    }
    fn observe_remote_base(&mut self) -> Option<RemoteRuleBase> {
        let tip = self.remote_oid();
        let rules = command(&self.remote, &["show", &format!("{tip}:{RULE_PATH}")]);
        Some(RemoteRuleBase {
            target: self.target.clone(),
            tip,
            active_rule: rules.status.success().then(|| d(&rules.stdout)),
        })
    }
    fn commit_ordinary(&mut self, review_record: &[u8]) -> Option<CommittedRuleCandidate> {
        self.commits.set(self.commits.get() + 1);
        if self.change_at_commit {
            let extra = "not-reviewed.txt";
            std::fs::write(self.local.join(extra), "unexpected").unwrap();
            git(&self.local, &["add", "--", extra]);
        }
        let record = std::str::from_utf8(review_record).ok()?;
        git(&self.local, &["commit", "--quiet", "-m", record]);
        let raw = git(&self.local, &["rev-parse", "HEAD"]);
        let parent = git(&self.local, &["show", "-s", "--format=%P", "HEAD"]);
        let tree = git(&self.local, &["show", "-s", "--format=%T", "HEAD"]);
        let rules = command(&self.local, &["show", "HEAD:.ai/governance/rules.toml"]);
        assert!(rules.status.success());
        if let Some(older) = &self.rewind_at_commit {
            git(
                &self.remote,
                &["update-ref", "refs/heads/main", older, &self.base_oid],
            );
        }
        if self.retarget_at_commit {
            self.target.endpoint = d(b"new endpoint, same tip");
        }
        if self.change_ref_at_commit {
            self.target.reference = d(b"refs/heads/other");
        }
        Some(CommittedRuleCandidate {
            revision: raw,
            parents: parent.split_whitespace().map(str::to_owned).collect(),
            tree: d(tree.as_bytes()),
            rules: d(&rules.stdout),
        })
    }
    fn push_ordinary_once(&mut self, request: OrdinaryRulePush<'_>) -> bool {
        let raw = git(&self.local, &["rev-parse", "HEAD"]);
        assert_eq!(raw, request.revision());
        assert!(self.target == *request.target());
        assert_eq!(self.remote_oid(), request.observed_prior_tip());
        self.pushes.set(self.pushes.get() + 1);
        if self.acknowledge_without_update {
            return true;
        }
        let refspec = format!("{raw}:refs/heads/main");
        let path = self.remote.to_str().unwrap();
        assert!(
            command(&self.local, &["push", "--quiet", path, &refspec])
                .status
                .success()
        );
        !self.lost_reply
    }
    fn inspect_original(&self, _: &Digest) -> SupervisorOriginalResult {
        let oid = self.remote_oid();
        if oid == self.base_oid {
            return SupervisorOriginalResult::Absent;
        }
        let record = git(&self.remote, &["show", "-s", "--format=%B", &oid]);
        let rules = command(
            &self.remote,
            &["show", &format!("{oid}:.ai/governance/rules.toml")],
        );
        if !rules.status.success() {
            return SupervisorOriginalResult::Absent;
        }
        SupervisorOriginalResult::Published {
            revision: d(oid.as_bytes()),
            record: record.into_bytes(),
            rules: rules.stdout,
        }
    }
}

#[test]
fn ordinary_local_git_requires_current_review_and_records_exact_original() {
    for (scenario, commits_expected, pushes_expected) in [
        ("missing", 0, 0),
        ("stale-review", 0, 0),
        ("rewound", 0, 0),
        ("moved-after-commit", 1, 0),
        ("retarget-after-commit", 1, 0),
        ("ref-after-commit", 1, 0),
        ("unconfirmed-send", 1, 1),
        ("stale-rule", 0, 0),
        ("first-rule", 1, 1),
        ("changed-stage", 0, 0),
        ("changed-commit", 1, 0),
        ("publish", 1, 1),
        ("lost-reply", 1, 1),
    ] {
        exercise_ordinary_local_git_case(scenario, commits_expected, pushes_expected);
    }
}

#[test]
fn trusted_published_rule_missing_at_remote_cannot_be_first_publication() {
    exercise_ordinary_local_git_case("trusted-published-missing", 0, 0);
}

#[test]
fn trusted_published_rule_digest_cannot_be_overwritten_by_remote_digest() {
    exercise_ordinary_local_git_case("trusted-different-digest", 0, 0);
}

#[test]
fn unknown_trusted_rule_state_cannot_be_minted_from_remote_readback() {
    exercise_ordinary_local_git_case("trusted-unknown", 0, 0);
}

fn exercise_ordinary_local_git_case(
    scenario: &str,
    commits_expected: usize,
    pushes_expected: usize,
) {
    let tmp = tempfile::tempdir().unwrap();
    let local = tmp.path().join("work");
    let remote = tmp.path().join("remote.git");
    std::fs::create_dir(&local).unwrap();
    std::fs::create_dir(&remote).unwrap();
    git(&local, &["init", "-q", "-b", "main"]);
    git(&remote, &["init", "-q", "--bare"]);
    for (k, v) in [
        ("user.name", "Fixture"),
        ("user.email", "fixture@example.invalid"),
        ("commit.gpgsign", "false"),
    ] {
        git(&local, &["config", k, v]);
    }
    std::fs::create_dir_all(local.join(".ai/governance")).unwrap();
    if !matches!(scenario, "first-rule" | "trusted-published-missing") {
        std::fs::write(local.join(RULE_PATH), PRIOR).unwrap();
        git(&local, &["add", "--", RULE_PATH]);
    }
    git(&local, &["commit", "--allow-empty", "-m", "older", "-q"]);
    let older = git(&local, &["rev-parse", "HEAD"]);
    git(
        &local,
        &["commit", "--allow-empty", "-m", "approved baseline", "-q"],
    );
    let base = git(&local, &["rev-parse", "HEAD"]);
    git(
        &local,
        &[
            "push",
            "-q",
            remote.to_str().unwrap(),
            "HEAD:refs/heads/main",
        ],
    );
    if scenario == "rewound" {
        git(&remote, &["update-ref", "refs/heads/main", &older, &base]);
        assert!(
            command(&local, &["merge-base", "--is-ancestor", &older, &base])
                .status
                .success()
        );
    }
    std::fs::create_dir_all(local.join(".ai/governance")).unwrap();
    std::fs::write(local.join(RULE_PATH), DRAFT).unwrap();
    git(&local, &["add", "--", RULE_PATH]);
    let tree = d(git(&local, &["write-tree"]).as_bytes());
    if scenario == "changed-stage" {
        std::fs::write(local.join(RULE_PATH), b"schema_version = 1\nrules = []\n\n").unwrap();
        git(&local, &["add", "--", RULE_PATH]);
    }
    let approved_parent = match scenario {
        "first-rule" | "trusted-published-missing" => None,
        "stale-rule" => Some(d(b"not the active rule bytes")),
        _ => Some(d(PRIOR)),
    };
    let binding = RuleChangeBinding {
        endpoint: d(b"local fixture"),
        parent: approved_parent,
        authority: RuleAuthorityVersion {
            epoch: 1,
            snapshot: d(b"fixture snapshot"),
        },
        product_policy: d(b"fixture policy"),
        candidate: d(DRAFT),
    };
    let review_digest = d(b"fixture successful review, gate and proof");
    let review = RulePrecommitObservation {
        facts: RuleWriteFacts {
            endpoint: binding.endpoint.clone(),
            state: match scenario {
                "trusted-published-missing" => RuleWriteState::Published(d(PRIOR)),
                "trusted-different-digest" => RuleWriteState::Published(d(b"other trusted rule")),
                "trusted-unknown" => RuleWriteState::Unknown,
                _ => binding
                    .parent
                    .clone()
                    .map_or(RuleWriteState::NeverPublished, RuleWriteState::Published),
            },
            product_policy: binding.product_policy.clone(),
            candidate: binding.candidate.clone(),
            authority: binding.authority.clone(),
            evidence: VerificationEvidence::Verified,
        },
        review_digest: if scenario == "stale-review" {
            d(b"old review receipt")
        } else {
            review_digest.clone()
        },
    };
    let before = git(&remote, &["rev-parse", "refs/heads/main"]);
    let claims = tmp.path().join("claims");
    std::fs::create_dir(&claims).unwrap();
    let cap = Dir::open_ambient_dir(&claims, ambient_authority()).unwrap();
    let journal = RuntimeRuleAttemptJournal::new(&cap, &claims);
    let commits = Cell::new(0);
    let pushes = Cell::new(0);
    let mut io = Fixture {
        local,
        remote,
        base_oid: base,
        review,
        tree,
        proof: scenario != "missing",
        commits: &commits,
        pushes: &pushes,
        lost_reply: scenario == "lost-reply",
        change_at_commit: scenario == "changed-commit",
        rewind_at_commit: (scenario == "moved-after-commit").then(|| older.clone()),
        target: OrdinaryRuleTarget {
            repository: d(b"fixture source"),
            endpoint: binding.endpoint.clone(),
            reference: d(b"refs/heads/main"),
        },
        retarget_at_commit: scenario == "retarget-after-commit",
        change_ref_at_commit: scenario == "ref-after-commit",
        acknowledge_without_update: scenario == "unconfirmed-send",
    };
    let request = RulePublicationRequest {
        reviewed: &binding,
        review_digest: &review_digest,
        rules: DRAFT,
    };
    let result = submit_normal_git_rule(&journal, &mut io, &request);
    match scenario {
        "missing" => assert_eq!(
            result,
            PublicationResult::Blocked(RuleChangeBlock::EvidenceUnverified)
        ),
        "stale-review" => assert_eq!(
            result,
            PublicationResult::Blocked(RuleChangeBlock::ReviewChanged)
        ),
        "rewound"
        | "moved-after-commit"
        | "stale-rule"
        | "trusted-published-missing"
        | "trusted-different-digest" => assert_eq!(
            result,
            PublicationResult::Blocked(RuleChangeBlock::ActiveParentChanged)
        ),
        "trusted-unknown" => assert_eq!(
            result,
            PublicationResult::Blocked(RuleChangeBlock::UnknownActiveState)
        ),
        "retarget-after-commit" | "ref-after-commit" => assert_eq!(
            result,
            PublicationResult::Blocked(RuleChangeBlock::EndpointChanged)
        ),
        "unconfirmed-send" => {
            assert_eq!(result, PublicationResult::AwaitingObservation);
            assert_eq!(
                submit_normal_git_rule(&journal, &mut io, &request),
                PublicationResult::AwaitingObservation
            );
        }
        "changed-stage" | "changed-commit" => assert_eq!(
            result,
            PublicationResult::Blocked(RuleChangeBlock::CandidateChanged)
        ),
        "publish" | "first-rule" => assert!(matches!(result, PublicationResult::Published(_))),
        "lost-reply" => {
            assert_eq!(result, PublicationResult::AwaitingObservation);
            let observed = inspect_normal_git_rule(&journal, &mut io, &request);
            assert!(matches!(observed, PublicationResult::Published(_)));
        }
        _ => unreachable!(),
    }
    assert_eq!(
        (commits.get(), pushes.get()),
        (commits_expected, pushes_expected)
    );
    if matches!(
        scenario,
        "trusted-published-missing" | "trusted-different-digest" | "trusted-unknown"
    ) {
        assert!(
            std::fs::read_dir(&claims).unwrap().next().is_none(),
            "inconsistent or unknown trusted state cannot install a durable attempt claim"
        );
    }
    if scenario == "moved-after-commit" {
        assert_eq!(io.remote_oid(), older);
        assert_eq!(
            io.observe_remote_base().unwrap().active_rule,
            Some(d(PRIOR))
        );
    } else {
        assert_eq!(
            io.remote_oid() == before,
            pushes_expected == 0 || scenario == "unconfirmed-send"
        );
    }
    if pushes_expected == 1 && scenario != "unconfirmed-send" {
        let author = git(
            &io.remote,
            &["show", "-s", "--format=%ae", &io.remote_oid()],
        );
        assert_eq!(author, "fixture@example.invalid");
        let unrelated_claims = tmp.path().join("unrelated-claims");
        std::fs::create_dir(&unrelated_claims).unwrap();
        let unrelated = Dir::open_ambient_dir(&unrelated_claims, ambient_authority()).unwrap();
        let unrelated_journal = RuntimeRuleAttemptJournal::new(&unrelated, &unrelated_claims);
        assert_eq!(
            inspect_normal_git_rule(&unrelated_journal, &mut io, &request),
            PublicationResult::AwaitingObservation
        );
        assert_eq!(pushes.get(), 1);
    }
}
