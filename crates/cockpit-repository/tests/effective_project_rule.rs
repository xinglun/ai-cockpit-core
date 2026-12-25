#[path = "support/git_directory_operand.rs"]
mod directory_operand;
use cockpit_core::Digest;
use cockpit_git::GitRepository;
use cockpit_repository::governance::effective_project_rule::{
    EffectiveProjectRule, EffectiveRuleLocator, EffectiveRuleMalformed, read_effective_project_rule,
};
use cockpit_repository::governance::project_rule_draft::PROJECT_RULE_DRAFT_PATH;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const INITIAL: &[u8] = b"schema_version = 1\nrules = []\n";
const UPDATED: &[u8] = b"schema_version = 1\n[[rules]]\nid = 'scope-current'\neffect = 'write'\ntarget = 'docs'\nrestriction = 'deny'\n";
const LOCAL: &[u8] = b"schema_version = 1\n[[rules]]\nid = 'scope-local'\neffect = 'delete'\ntarget = 'docs'\nrestriction = 'deny'\n";

struct Fixture {
    _directory: tempfile::TempDir,
    bare: PathBuf,
    author: PathBuf,
    checkout: PathBuf,
    initial: String,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let bare = directory.path().join("remote.git");
        let author = directory.path().join("remote-tree");
        let checkout = directory.path().join("checkout");
        fs::create_dir(&author).unwrap();
        git(
            directory.path(),
            [
                "init",
                "-q",
                "--bare",
                "--initial-branch=main",
                bare.to_str().unwrap(),
            ],
        );
        let mut fixture = Self {
            _directory: directory,
            bare,
            author,
            checkout,
            initial: String::new(),
        };
        fixture.initial = fixture.publish(Some(INITIAL));
        git(
            fixture._directory.path(),
            [
                "clone",
                "-q",
                "--no-local",
                fixture.bare.to_str().unwrap(),
                fixture.checkout.to_str().unwrap(),
            ],
        );
        git(
            &fixture.checkout,
            ["remote", "set-url", "origin", "../remote.git"],
        );
        fixture
    }

    fn publish(&self, bytes: Option<&[u8]>) -> String {
        write_rule(&self.author, bytes);
        let root = directory_operand::git_directory_operand(&self.bare);
        let work = directory_operand::git_directory_operand(&self.author);
        git(
            &self.author,
            ["--git-dir", &root, "--work-tree", &work, "add", "-A"],
        );
        git(
            &self.author,
            [
                "--git-dir",
                &root,
                "--work-tree",
                &work,
                "commit",
                "-qm",
                "fixture branch revision",
            ],
        );
        git(&self.author, ["--git-dir", &root, "rev-parse", "HEAD"])
    }

    fn read(&self, branch: &str) -> EffectiveProjectRule {
        let git = GitRepository::discover(&self.checkout).unwrap();
        let url = git.unique_fetch_remote_url("origin").unwrap();
        read_effective_project_rule(
            &git,
            &EffectiveRuleLocator {
                remote: "origin",
                bound_fetch_url: &url,
                full_ref: branch,
            },
        )
    }
}

fn write_rule(root: &Path, bytes: Option<&[u8]>) {
    let file = root.join(PROJECT_RULE_DRAFT_PATH);
    if let Some(bytes) = bytes {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    } else {
        fs::remove_file(file).unwrap();
    }
}

fn git<const N: usize>(directory: &Path, args: [&str; N]) -> String {
    let output = Command::new("git")
        .current_dir(directory)
        .args([
            "-c",
            "user.name=Fixture author",
            "-c",
            "user.email=fixture@example.invalid",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {:?}", output.stderr);
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn assert_current(rule: EffectiveProjectRule, oid: &str, source: &[u8], rule_id: Option<&str>) {
    let EffectiveProjectRule::Current {
        commit_oid,
        rule_digest,
        rules,
        ..
    } = rule
    else {
        panic!("wanted current remote rule, got {rule:?}");
    };
    assert_eq!(commit_oid, oid);
    assert_eq!(rule_digest, Digest::sha256_bytes(source));
    assert_eq!(rules.rules().next().map(|rule| rule.id().as_str()), rule_id);
}

#[test]
fn current_remote_rule_ignores_worktree_index_local_commit_and_stale_tracking() {
    let f = Fixture::new();
    write_rule(&f.checkout, Some(LOCAL));
    assert_current(f.read("refs/heads/main"), &f.initial, INITIAL, None);
    git(&f.checkout, ["add", "--", PROJECT_RULE_DRAFT_PATH]);
    assert_current(f.read("refs/heads/main"), &f.initial, INITIAL, None);
    git(&f.checkout, ["commit", "-qm", "local rule edit"]);
    assert_current(f.read("refs/heads/main"), &f.initial, INITIAL, None);
    let fresh = f.publish(Some(UPDATED));
    assert_current(
        f.read("refs/heads/main"),
        &fresh,
        UPDATED,
        Some("scope-current"),
    );
    assert_eq!(
        git(&f.checkout, ["rev-parse", "refs/remotes/origin/main"]),
        f.initial
    );
    assert!(!f.checkout.join(".git/FETCH_HEAD").exists());
    assert_eq!(
        fs::read(f.checkout.join(PROJECT_RULE_DRAFT_PATH)).unwrap(),
        LOCAL
    );
}

#[test]
fn missing_malformed_and_unavailable_remote_are_distinct_and_never_use_local_shadow() {
    let f = Fixture::new();
    write_rule(&f.checkout, Some(LOCAL));
    assert_eq!(
        f.read("refs/heads/missing"),
        EffectiveProjectRule::MissingBranch
    );
    let malformed = f.publish(Some(b"not a legal rule document\n"));
    assert!(
        matches!(f.read("refs/heads/main"), EffectiveProjectRule::Malformed {
        commit_oid, reason: EffectiveRuleMalformed::Draft(_),
    } if commit_oid == malformed)
    );
    let missing = f.publish(None);
    assert_eq!(
        f.read("refs/heads/main"),
        EffectiveProjectRule::MissingFile {
            commit_oid: missing
        },
    );
    fs::rename(&f.bare, f.bare.with_extension("offline")).unwrap();
    assert!(matches!(
        f.read("refs/heads/main"),
        EffectiveProjectRule::Unavailable(_)
    ));
    assert_eq!(
        git(&f.checkout, ["rev-parse", "refs/remotes/origin/main"]),
        f.initial
    );
}

#[test]
fn nonregular_and_oversize_remote_rules_cannot_become_effective() {
    let f = Fixture::new();
    let oversized = f.publish(Some(&vec![b'a'; 64 * 1024 + 1]));
    assert!(
        matches!(f.read("refs/heads/main"), EffectiveProjectRule::Malformed {
        commit_oid,
        reason: EffectiveRuleMalformed::Draft(
            cockpit_repository::governance::project_rule_draft::ProjectRuleDraftError::TooLarge { .. }
        ),
    } if commit_oid == oversized)
    );

    let remote = directory_operand::git_directory_operand(&f.bare);
    let work = directory_operand::git_directory_operand(&f.author);
    let blob = git(
        &f.author,
        [
            "--git-dir",
            &remote,
            "hash-object",
            "-w",
            PROJECT_RULE_DRAFT_PATH,
        ],
    );
    let entry = format!("120000,{blob},{PROJECT_RULE_DRAFT_PATH}");
    git(
        &f.author,
        [
            "--git-dir",
            &remote,
            "--work-tree",
            &work,
            "update-index",
            "--cacheinfo",
            &entry,
        ],
    );
    git(
        &f.author,
        [
            "--git-dir",
            &remote,
            "--work-tree",
            &work,
            "commit",
            "-qm",
            "fixture nonregular rule",
        ],
    );
    let nonregular = git(&f.author, ["--git-dir", &remote, "rev-parse", "HEAD"]);
    assert_eq!(
        f.read("refs/heads/main"),
        EffectiveProjectRule::Malformed {
            commit_oid: nonregular,
            reason: EffectiveRuleMalformed::NotRegular,
        }
    );
}

#[test]
fn configured_rule_review_reads_fresh_selected_base_without_a_tracking_ref() {
    use cockpit_protocol::DevelopmentBaseSelection;
    use cockpit_repository::governance::effective_project_rule::{
        ConfiguredRuleReviewBase, ConfiguredRuleReviewError, read_configured_rule_review_base,
    };
    let f = Fixture::new();
    assert!(matches!(
        read_configured_rule_review_base(&f.checkout),
        Err(ConfiguredRuleReviewError::Unconfigured)
    ));
    cockpit_repository::attach_with_development_base(
        &f.checkout,
        &DevelopmentBaseSelection {
            remote: "origin".to_owned(),
            branch: "main".to_owned(),
        },
    )
    .unwrap();
    git(
        &f.checkout,
        ["update-ref", "-d", "refs/remotes/origin/main"],
    );
    write_rule(&f.checkout, Some(LOCAL));
    let latest = f.publish(Some(UPDATED));
    let current = read_configured_rule_review_base(&f.checkout).unwrap();
    let ConfiguredRuleReviewBase::Current {
        oid,
        rules,
        rules_digest,
        ..
    } = current
    else {
        panic!("expected live selected rule base");
    };
    assert_eq!(oid, latest);
    assert_eq!(rules_digest, Digest::sha256_bytes(UPDATED));
    assert_eq!(rules.rules().next().unwrap().id().as_str(), "scope-current");
    assert_eq!(
        fs::read(f.checkout.join(PROJECT_RULE_DRAFT_PATH)).unwrap(),
        LOCAL
    );
    assert!(!f.checkout.join(".git/FETCH_HEAD").exists());
    let budget_source = format!(
        r#"schema_version = 2
rules = []
cases = []
[publication_budget]
family = "configured_rule_publication"
capacity = 1
parent_origin = "{}"
original_manifest = "{}"
original_receipt = "{}"
[[publication_budget.members]]
work_item = "WI-native"
grant = "{}"
"#,
        Digest::sha256_bytes(b"original-plan"),
        Digest::sha256_bytes(b"original-manifest"),
        Digest::sha256_bytes(b"original-receipt"),
        Digest::sha256_bytes(b"exact-grant"),
    );
    let budget_tip = f.publish(Some(budget_source.as_bytes()));
    assert!(matches!(
        read_configured_rule_review_base(&f.checkout).unwrap(),
        ConfiguredRuleReviewBase::Current { oid, publication_budget: Some(_), rules_digest, .. }
        if oid == budget_tip && rules_digest == Digest::sha256_bytes(budget_source.as_bytes())
    ));
    let no_rules = f.publish(None);
    assert_eq!(
        read_configured_rule_review_base(&f.checkout),
        Ok(ConfiguredRuleReviewBase::NoProjectRules { oid: no_rules })
    );
    fs::rename(&f.bare, f.bare.with_extension("offline")).unwrap();
    assert!(matches!(
        read_configured_rule_review_base(&f.checkout),
        Err(ConfiguredRuleReviewError::RemoteUnavailable(_))
    ));
}

#[test]
fn detached_or_mismatched_local_attachment_never_supplies_rule_review_authority() {
    use cockpit_protocol::DevelopmentBaseSelection;
    use cockpit_repository::governance::effective_project_rule::{
        ConfiguredRuleReviewError, read_configured_rule_review_base,
    };
    let f = Fixture::new();
    cockpit_repository::attach_with_development_base(
        &f.checkout,
        &DevelopmentBaseSelection {
            remote: "origin".to_owned(),
            branch: "main".to_owned(),
        },
    )
    .unwrap();
    let profile = f.checkout.join(".ai/project.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&fs::read(&profile).unwrap()).unwrap();
    value["repositoryId"] = serde_json::json!(Digest::sha256_bytes(b"other checkout identity"));
    fs::write(&profile, serde_json::to_vec(&value).unwrap()).unwrap();
    assert_eq!(
        read_configured_rule_review_base(&f.checkout),
        Err(ConfiguredRuleReviewError::AttachmentUnverified)
    );
}

#[test]
fn declared_rule_review_prepares_only_exact_staged_rule_material() {
    use cockpit_protocol::DevelopmentBaseSelection;
    use cockpit_repository::governance::declared_rule_review::{
        DeclaredRuleReviewError, prepare_declared_project_rule_review,
    };
    let fixture = Fixture::new();
    cockpit_repository::attach_with_development_base(
        &fixture.checkout,
        &DevelopmentBaseSelection {
            remote: "origin".to_owned(),
            branch: "main".to_owned(),
        },
    )
    .unwrap();
    let scope = [PROJECT_RULE_DRAFT_PATH.to_owned()];
    let review = b"schema_version = 2\nrules = []\ncases = []\n";
    write_rule(&fixture.checkout, Some(review));
    assert!(
        prepare_declared_project_rule_review(&fixture.checkout, &scope, &[])
            .unwrap()
            .is_none()
    );
    git(&fixture.checkout, ["add", "--", PROJECT_RULE_DRAFT_PATH]);
    assert!(
        prepare_declared_project_rule_review(&fixture.checkout, &["README.md".to_owned()], &[])
            .unwrap()
            .is_none()
    );
    let candidate = prepare_declared_project_rule_review(&fixture.checkout, &scope, &[])
        .unwrap()
        .expect("candidate material, not approval");
    assert_eq!(candidate.rule_digest(), &Digest::sha256_bytes(review));
    assert_eq!(candidate.effective_tip(), fixture.initial.as_str());
    fs::write(
        fixture.checkout.join("other-data"),
        "unreviewed fixture file",
    )
    .unwrap();
    git(&fixture.checkout, ["add", "--", "other-data"]);
    assert!(matches!(
        prepare_declared_project_rule_review(&fixture.checkout, &scope, &[]),
        Err(DeclaredRuleReviewError::StagedCandidateUnverified)
    ));
    assert_eq!(
        git(&fixture.checkout, ["rev-parse", "HEAD"]),
        fixture.initial
    );
}
