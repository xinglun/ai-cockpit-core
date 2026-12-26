#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

#[path = "../../../tests/support/ssh_test_fixture_directory.rs"]
mod ssh_test_fixture_directory;
use ssh_test_fixture_directory::validated_platform_ssh_fixture;

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const RULE: &str = ".ai/governance/rules.toml";
const WI: &str = "WI-RULE-REVIEW";
const SCHEMA_TWO: &str = r#"schema_version = 2
[[rules]]
id = "review"
effect = "publish"
target = "repository-revision"
destination = "configured-branch"
restriction = "deny"
[[cases]]
rule = "review"
scenario = "exact_selector"
expect = "denied"
[[cases]]
rule = "review"
scenario = "wrong_effect"
expect = "unavailable"
[[cases]]
rule = "review"
scenario = "missing_authority"
expect = "unavailable"
"#;

fn git<P: AsRef<std::ffi::OsStr>>(repo: &Path, args: impl IntoIterator<Item = P>) -> Output {
    let mut command = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(key);
        }
    }
    let output = command
        .args(args)
        .current_dir(repo)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn run_command(repo: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(crate::stable_fixture_cli::path());
    command
        .args(args)
        .args(["--repo"])
        .arg(repo)
        .current_dir(repo);
    command
}

fn run(repo: &Path, args: &[&str]) -> Output {
    run_command(repo, args).output().unwrap()
}

fn run_without_fixture_git_config() -> bool {
    let expected_global = if cfg!(windows) { "NUL" } else { "/dev/null" };
    if std::env::var("GIT_CONFIG_NOSYSTEM").as_deref() != Ok("1")
        || std::env::var("GIT_CONFIG_GLOBAL").as_deref() != Ok(expected_global)
    {
        return false;
    }

    let home = tempfile::tempdir().unwrap();
    let thread = std::thread::current();
    let test = thread.name().expect("named rule publication fixture");
    let mut child = Command::new(std::env::current_exe().unwrap());
    child
        .args(["--exact", test, "--nocapture"])
        .env("COCKPIT_TEST_BOUNDED_PIPE_TRACE", "1")
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env_remove("GIT_CONFIG_NOSYSTEM")
        .env_remove("GIT_CONFIG_GLOBAL");
    let output = cockpit_git::with_observation_deadline(
        std::time::Instant::now() + std::time::Duration::from_secs(300),
        || cockpit_git::observation_output(child),
    )
    .expect("bounded rule publication fixture child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.success
            && stdout.lines().any(|line| {
                line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored;")
            }),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    true
}

fn success(repo: &Path, args: &[&str]) -> Output {
    let result = run(repo, args);
    assert!(
        result.status.success(),
        "{args:?}: {}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    result
}

#[test]
fn authorized_staged_rule_change_cannot_substitute_an_ordinary_verify_receipt() {
    let base = tempfile::tempdir().unwrap();
    let repo = base.path().join("repo");
    let remote = base.path().join("remote.git");
    let controls = base.path().join("controls.json");
    fs::create_dir(&repo).unwrap();
    git(&repo, ["init", "-q", "-b", "main"]);
    git(&repo, ["config", "user.name", "Rule fixture"]);
    git(&repo, ["config", "user.email", "fixture@example.invalid"]);
    git(&repo, ["config", "commit.gpgsign", "false"]);
    fs::create_dir_all(repo.join(".ai/governance")).unwrap();
    fs::write(
        repo.join(RULE),
        "schema_version = 2\nrules = []\ncases = []\n",
    )
    .unwrap();
    git(&repo, ["add", "--", RULE]);
    git(&repo, ["commit", "-qm", "fixture baseline"]);
    let head = git(&repo, ["rev-parse", "HEAD"]).stdout;
    git(
        &repo,
        [
            "clone",
            "-q",
            "--bare",
            "--no-local",
            ".",
            remote.to_str().unwrap(),
        ],
    );
    git(&repo, ["remote", "add", "origin", remote.to_str().unwrap()]);
    git(&repo, ["fetch", "-q", "origin", "main"]);

    success(&repo, &["attach", "--development-base", "origin:main"]);
    let linked = base.path().join("worktree");
    git(
        &repo,
        [
            "worktree",
            "add",
            "-qb",
            "fixture-rule-review",
            "../worktree",
            "HEAD",
        ],
    );
    let repo = linked;
    success(&repo, &["attach"]);
    let status = success(&repo, &["status", "--json"]);
    let normal: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap();
    assert!(normal.is_object());
    assert!(!repo.join("Cargo.toml").exists());

    success(
        &repo,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            WI,
            "--intent",
            "Review one project rule",
            "--goal",
            "Verify pending exact review behavior",
            "--scope",
            RULE,
            "--authority",
            "authorized",
            "--acceptance",
            "A1: rule is verified",
            "--required-evidence",
            "verification",
        ],
    );
    fs::write(repo.join(RULE), SCHEMA_TWO).unwrap();
    git(&repo, ["add", "--", RULE]);
    success(
        &repo,
        &[
            "preflight",
            "--contract",
            ".ai/work-items/active/WI-RULE-REVIEW.contract.json",
        ],
    );
    success(&repo, &["checkpoint", "--id", WI]);
    fs::write(&controls,br#"{"acceptanceEvidence":[{"acceptanceId":"A1","evidence":[{"type":"test","path":".ai/governance/rules.toml","locator":"fixture intention","verification":"passed"}]}],"intentAlignment":{"state":"resolved","evidence":[".ai/governance/rules.toml"]}}"#).unwrap();
    success(
        &repo,
        &[
            "work-item",
            "controls",
            "--id",
            WI,
            "--input",
            controls.to_str().unwrap(),
        ],
    );

    let offline = remote.with_extension("offline");
    fs::rename(&remote, &offline).unwrap();
    let result = success(
        &repo,
        &[
            "verify",
            "--work-item",
            WI,
            "--command",
            "cargo",
            "--args=--version",
            "--plan-only",
        ],
    );
    let plan: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(plan["state"], "planned");
    assert_eq!(plan["processesSpawned"], 0);
    fs::rename(&offline, &remote).unwrap();

    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").to_owned(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: cockpit_core::Digest::sha256_bytes(
            &fs::read(crate::stable_fixture_cli::path()).unwrap(),
        ),
    };
    let prepare_for = |work_item_id: &str| {
        let snapshot = cockpit_git::GitRepository::discover(&repo)
            .unwrap()
            .snapshot()
            .unwrap();
        cockpit_repository::governance::declared_rule_review::prepare_managed_rule_review_subject(
            cockpit_repository::DeclaredVerificationPreflightInput {
                purpose: cockpit_repository::DeclaredVerificationPurpose::Execute,
                root: &repo,
                work_item_id,
                runtime: &runtime,
                snapshot: &snapshot,
                caller: None,
            },
        )
    };
    let prepared = prepare_for(WI)
        .unwrap()
        .expect("private follow-up plan, not approval");
    assert!(prepared.gate_plan().validate_receipt_digest().is_ok());
    assert_eq!(prepared.work_item(), WI);
    assert_eq!(
        prepared.gate_plan().head_revision,
        prepared.private_revision().tested_revision()
    );
    assert_eq!(
        prepared.gate_plan().base_revision,
        prepared.private_revision().original_parent_oid()
    );
    let recheck_for = |work_item_id: &str| {
        let snapshot = cockpit_git::GitRepository::discover(&repo)
            .unwrap()
            .snapshot()
            .unwrap();
        prepared.recheck_subject_at_result_boundary(
            &cockpit_repository::DeclaredVerificationPreflightInput {
                purpose: cockpit_repository::DeclaredVerificationPurpose::Execute,
                root: &repo,
                work_item_id,
                runtime: &runtime,
                snapshot: &snapshot,
                caller: None,
            },
        )
    };
    recheck_for(WI).unwrap();
    assert!(recheck_for("WI-OTHER").is_err());
    let alternate = base.path().join("other-remote.git");
    git(
        base.path(),
        [
            "clone",
            "-q",
            "--bare",
            remote.to_str().unwrap(),
            alternate.to_str().unwrap(),
        ],
    );
    git(
        &repo,
        ["remote", "set-url", "origin", alternate.to_str().unwrap()],
    );
    assert_eq!(
        git(&alternate, ["rev-parse", "refs/heads/main"]).stdout,
        head
    );
    let switched = recheck_for(WI).unwrap_err().to_string();
    assert!(
        switched.contains("managed_rule_source_changed"),
        "{switched}"
    );
    assert!(
        !switched.contains(alternate.to_str().unwrap()),
        "{switched}"
    );
    git(
        &repo,
        ["remote", "set-url", "origin", remote.to_str().unwrap()],
    );
    recheck_for(WI).unwrap();

    assert!(
        !prepared
            .private_revision()
            .root()
            .join("Cargo.toml")
            .exists()
    );
    use cockpit_core::governance::project_rule_draft::candidate_certificate::{
        RuleCandidateError, acceptance_cases::RuleAcceptanceError,
    };
    use cockpit_repository::governance::declared_rule_review::NativeObjectRuleReviewError;
    let review_for = || {
        let snapshot = cockpit_git::GitRepository::discover(&repo)
            .unwrap()
            .snapshot()
            .unwrap();
        prepared.review_exact_object_source(
            &cockpit_repository::DeclaredVerificationPreflightInput {
                purpose: cockpit_repository::DeclaredVerificationPurpose::Execute,
                root: &repo,
                work_item_id: WI,
                runtime: &runtime,
                snapshot: &snapshot,
                caller: None,
            },
            None,
        )
    };
    assert_eq!(
        review_for().unwrap_err(),
        NativeObjectRuleReviewError::RuleCasesRejected(RuleAcceptanceError::Candidate(
            RuleCandidateError::AuthorityUnavailable,
        )),
    );
    let review_configured = || {
        let snapshot = cockpit_git::GitRepository::discover(&repo)
            .unwrap()
            .snapshot()
            .unwrap();
        prepared.review_configured_publication_candidates(
            &cockpit_repository::DeclaredVerificationPreflightInput {
                purpose: cockpit_repository::DeclaredVerificationPurpose::Execute,
                root: &repo,
                work_item_id: WI,
                runtime: &runtime,
                snapshot: &snapshot,
                caller: None,
            },
        )
    };
    let read_only_cases = review_configured().unwrap();
    assert_eq!(read_only_cases.verified_cases(), 3);
    assert_eq!(read_only_cases.runtime_digest(), &runtime.runtime_digest);
    assert_eq!(
        read_only_cases.reference_digest(),
        &cockpit_core::Digest::sha256_bytes(b"refs/heads/main")
    );
    assert_eq!(
        read_only_cases.prior_tip(),
        std::str::from_utf8(&head).unwrap().trim()
    );
    assert!(
        read_only_cases
            .gate_digest()
            .as_str()
            .starts_with("sha256:")
    );
    let snapshot = cockpit_git::GitRepository::discover(&repo)
        .unwrap()
        .snapshot()
        .unwrap();
    assert!(matches!(
        prepared.review_configured_publication_before(
            &cockpit_repository::DeclaredVerificationPreflightInput {
                purpose: cockpit_repository::DeclaredVerificationPurpose::Execute,
                root: &repo,
                work_item_id: WI,
                runtime: &runtime,
                snapshot: &snapshot,
                caller: None,
            },
            std::time::Instant::now(),
        ),
        Err(NativeObjectRuleReviewError::GateDeadlineExceeded)
    ));
    assert_eq!(
        read_only_cases.candidate_bytes(),
        &cockpit_core::Digest::sha256_bytes(SCHEMA_TWO.as_bytes())
    );
    assert_eq!(git(&remote, ["rev-parse", "refs/heads/main"]).stdout, head);
    let copied_rule = prepared.private_revision().root().join(RULE);
    let original_private_bytes = fs::read(&copied_rule).unwrap();
    let mut comment_only_change = original_private_bytes.clone();
    comment_only_change.extend_from_slice(b"\n# same parsed rule, different bytes\n");
    fs::write(&copied_rule, &comment_only_change).unwrap();
    assert_eq!(
        review_for().unwrap_err(),
        cockpit_repository::governance::declared_rule_review::NativeObjectRuleReviewError::ExactSourceUnavailable
    );
    fs::write(copied_rule, original_private_bytes).unwrap();
    let managed = || {
        run(
            &repo,
            &[
                "verify-managed",
                "--runtime",
                &crate::stable_fixture_cli::path(),
                "--work-item",
                WI,
            ],
        )
    };
    let exact_index = git(&repo, ["ls-files", "--stage", "-z"]).stdout;
    let aligned = managed();
    let aligned_output = String::from_utf8_lossy(&aligned.stderr);
    assert!(
        aligned_output.contains("managed_rule_destination_observed")
            && aligned_output.contains("publication not authorized"),
        "stderr={aligned_output}; stdout={}",
        String::from_utf8_lossy(&aligned.stdout),
    );

    let divergent = base.path().join("not-the-configured-destination.git");
    git(
        &repo,
        [
            "remote",
            "set-url",
            "--push",
            "origin",
            divergent.to_str().unwrap(),
        ],
    );
    let mismatched = managed();
    let mismatched_output = String::from_utf8_lossy(&mismatched.stderr);
    assert!(!mismatched.status.success());
    assert!(
        mismatched_output.contains("managed_rule_destination_unverified"),
        "{mismatched_output}"
    );
    assert!(
        !mismatched_output.contains(divergent.to_str().unwrap()),
        "{mismatched_output}"
    );
    assert!(
        !mismatched_output.contains("managed_rule_destination_observed"),
        "{mismatched_output}"
    );
    assert!(
        !mismatched_output.contains("Verification progress: started"),
        "{mismatched_output}"
    );
    git(&repo, ["config", "--unset-all", "remote.origin.pushurl"]);
    assert_eq!(
        git(&repo, ["ls-files", "--stage", "-z"]).stdout,
        exact_index
    );
    assert_eq!(git(&repo, ["rev-parse", "HEAD"]).stdout, head);
    assert_eq!(git(&remote, ["rev-parse", "refs/heads/main"]).stdout, head);

    fs::write(repo.join(RULE), "schema_version = 1\nrules = []\n").unwrap();
    git(&repo, ["add", "--", RULE]);
    assert!(prepare_for(WI).is_err());
    let legacy = run(
        &repo,
        &[
            "verify",
            "--work-item",
            WI,
            "--command",
            "cargo",
            "--args=--version",
        ],
    );
    assert!(!legacy.status.success());
    let legacy_error = String::from_utf8_lossy(&legacy.stderr);
    assert!(
        legacy_error.contains("managed_rule_invalid_draft"),
        "{legacy_error}"
    );
    assert!(
        !legacy_error.contains("Verification progress: started"),
        "{legacy_error}"
    );
    fs::write(repo.join(RULE), SCHEMA_TWO).unwrap();
    git(&repo, ["add", "--", RULE]);

    let execution = run(
        &repo,
        &[
            "verify",
            "--work-item",
            WI,
            "--command",
            "cargo",
            "--args=--version",
        ],
    );
    assert!(!execution.status.success(), "{:?}", execution.stdout);
    let error = String::from_utf8_lossy(&execution.stderr);
    assert!(error.contains("managed_rule_review_pending"), "{error}");
    assert!(!error.contains("privateRevision="), "{error}");
    assert!(!error.contains("gatePlan=sha256:"), "{error}");
    assert!(!error.contains("Verification progress: started"), "{error}");
    assert_eq!(git(&repo, ["rev-parse", "HEAD"]).stdout, head);
    assert_eq!(git(&remote, ["rev-parse", "refs/heads/main"]).stdout, head);
    let active = repo.join(".ai/work-items/active");
    fs::copy(
        active.join("WI-RULE-REVIEW.contract.json"),
        active.join("WI-OTHER.contract.json"),
    )
    .unwrap();
    fs::copy(
        active.join("WI-RULE-REVIEW.summary.json"),
        active.join("WI-OTHER.summary.json"),
    )
    .unwrap();
    assert!(prepare_for("WI-OTHER").is_err());
    let other = run(
        &repo,
        &[
            "verify",
            "--work-item",
            "WI-OTHER",
            "--command",
            "cargo",
            "--args=--version",
        ],
    );
    assert!(!other.status.success());
    let other_error = String::from_utf8_lossy(&other.stderr);
    assert!(!other_error.contains("privateRevision="), "{other_error}");
    assert!(
        !other_error.contains("Verification progress: started"),
        "{other_error}"
    );
    fs::remove_file(active.join("WI-OTHER.contract.json")).unwrap();
    fs::remove_file(active.join("WI-OTHER.summary.json")).unwrap();

    let old_tree = git(&remote, ["rev-parse", "HEAD^{tree}"]).stdout;
    let old_tree = std::str::from_utf8(&old_tree).unwrap().trim();
    let old_head = std::str::from_utf8(&head).unwrap().trim();
    let moved = git(
        &remote,
        [
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit-tree",
            old_tree,
            "-p",
            old_head,
            "-m",
            "synthetic remote advance",
        ],
    )
    .stdout;
    let moved_oid = std::str::from_utf8(&moved).unwrap().trim();
    git(
        &remote,
        ["update-ref", "refs/heads/main", moved_oid, old_head],
    );
    assert!(prepare_for(WI).is_err());
    assert!(recheck_for(WI).is_err());
    let stale = run(
        &repo,
        &[
            "verify",
            "--work-item",
            WI,
            "--command",
            "cargo",
            "--args=--version",
        ],
    );
    assert!(!stale.status.success());
    let stale_error = String::from_utf8_lossy(&stale.stderr);
    assert!(
        stale_error.contains("managed_rule_parent_changed"),
        "{stale_error}"
    );
    assert!(!stale_error.contains("privateRevision="), "{stale_error}");
    assert!(
        !stale_error.contains("Verification progress: started"),
        "{stale_error}"
    );
    assert_eq!(git(&repo, ["rev-parse", "HEAD"]).stdout, head);
    assert_eq!(git(&remote, ["rev-parse", "refs/heads/main"]).stdout, moved);

    assert_eq!(
        git(&repo, ["diff", "--cached", "--name-only"]).stdout,
        b".ai/governance/rules.toml\n"
    );
}

#[test]
fn configured_rule_submission_uses_exact_wi_grant_and_local_git_readback() {
    exercise_exact_configured_rule_submission(false, false, None);
}

#[test]
fn submit_project_rule_cli_checks_ordinary_wi_and_reads_back_local_git() {
    exercise_configured_rule_submission_fixture(
        true,
        false,
        None,
        FixturePublication::UnderBusinessDeny,
    );
}

#[test]
fn submit_project_rule_mcp_requires_explicit_apply_and_reads_back_local_git() {
    exercise_configured_rule_submission_fixture(
        true,
        true,
        None,
        FixturePublication::UnderBusinessDeny,
    );
}

#[test]
fn first_rule_requires_verified_remote_absence_in_both_cli_and_mcp() {
    for mcp in [false, true] {
        exercise_configured_rule_submission_fixture(true, mcp, None, FixturePublication::FirstRule);
    }
}

#[test]
#[ignore = "explicit fixture-only loopback SSH server + isolated agent"]
fn submit_project_rule_uses_configured_ssh_and_one_attempt() {
    let root = std::path::PathBuf::from(std::env::var_os("COCKPIT_SSH_APP_FIXTURE").unwrap());
    let root = validated_platform_ssh_fixture(&root, "cockpit-v5-ssh-app.")
        .expect("SSH fixture must be an immediate, named, nonsymlink directory in the platform test temp directory");
    let use_mcp = std::env::var("COCKPIT_SSH_APP_SURFACE").as_deref() == Ok("mcp");
    exercise_exact_configured_rule_submission(true, use_mcp, Some(&root));
}

fn call_submission_mcp(repo: &Path, arguments: serde_json::Value) -> serde_json::Value {
    call_mcp_tool(repo, "project_rule_submit", arguments)
}

fn call_mcp_tool(repo: &Path, name: &str, arguments: serde_json::Value) -> serde_json::Value {
    use std::io::Write;
    let mut child = Command::new(crate::stable_fixture_cli::path())
        .args(["mcp", "--repo"])
        .arg(repo)
        .current_dir(repo)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for request in [
        serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"rule-fixture","version":"1"}}}),
        serde_json::json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":name,"arguments":arguments}}),
    ] {
        writeln!(input, "{request}").unwrap();
    }
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .find(|frame| frame["id"] == 2)
        .expect("MCP tool response")["result"]
        .clone()
}

/// Plays the responsible person: the submission must first wait, then their
/// decision is recorded for that exact request.
fn record_approval(repo: &Path, request: &str) {
    success(
        repo,
        &[
            "work-item",
            "rule-change-decision",
            "--id",
            WI,
            "--request",
            request,
            "--human-decision",
            "approve_rule_change",
            "--actor",
            "fixture-owner",
            "--authority-source",
            "fixture-instruction",
            "--reason",
            "synthetic owner approval",
        ],
    );
}

fn approve_waiting_change(repo: &Path) {
    let waiting = run(repo, &["submit-project-rule", "--work-item", WI]);
    assert!(!waiting.status.success(), "{waiting:?}");
    let report: serde_json::Value = serde_json::from_slice(&waiting.stdout).unwrap();
    assert_eq!(report["state"], "awaiting_approval", "{report}");
    record_approval(repo, report["request"].as_str().unwrap());
}

fn exercise_exact_configured_rule_submission(cli: bool, mcp: bool, ssh: Option<&Path>) {
    exercise_configured_rule_submission_fixture(cli, mcp, ssh, FixturePublication::Standard);
}

#[test]
fn configured_budget_with_no_original_receipt_cannot_mint_or_send() {
    exercise_configured_rule_submission_fixture(
        false,
        false,
        None,
        FixturePublication::MissingOrigin,
    );
}

#[test]
fn confirmed_rule_receipt_write_failure_never_resends() {
    exercise_configured_rule_submission_fixture(
        true,
        false,
        None,
        FixturePublication::ReceiptUnavailable,
    );
}

#[test]
fn capacity_bootstrap_is_published_but_unbound_effect_stays_closed() {
    exercise_configured_rule_submission_fixture(
        true,
        false,
        None,
        FixturePublication::CapacityBootstrap,
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FixturePublication {
    Standard,
    MissingOrigin,
    ReceiptUnavailable,
    CapacityBootstrap,
    UnderBusinessDeny,
    FirstRule,
}

fn exercise_configured_rule_submission_fixture(
    cli: bool,
    mcp: bool,
    ssh: Option<&Path>,
    fixture_case: FixturePublication,
) {
    if ssh.is_none() && run_without_fixture_git_config() {
        return;
    }
    use cockpit_protocol::{
        AssuranceLevel, DevelopmentBaseSelection, PUBLISH_CONFIGURED_PROJECT_RULES_ACTION,
        RuntimeContext, TaskAuthorizationCaller, TaskAuthorizationPolicy,
    };
    use cockpit_repository::governance::{
        effective_project_rule::{ConfiguredRuleReviewBase, read_configured_rule_review_base},
        rule_publication::qualified_local::{
            QualifiedLocalRuleRefusal, QualifiedLocalRuleSubmission,
            configured_local_rule_owner_target, submit_configured_local_project_rule,
        },
    };
    use cockpit_repository::{
        DeclaredVerificationPreflightInput, DeclaredVerificationPurpose, WorkItemStartOptions,
        attach_with_development_base, checkpoint_work_item_with_caller,
        preflight_work_item_with_runtime_report, record_work_item_governance_controls_with_runtime,
        repository_id, start_work_item_with_options,
    };
    use serde_json::{Value, json};

    let armed_rules = format!(
        "{SCHEMA_TWO}\n[publication_budget]\nfamily = \"configured_rule_publication\"\ncapacity = 1\nparent_origin = \"{}\"\n",
        cockpit_core::Digest::sha256_bytes(b"approved capacity fixture"),
    );
    let updated_business_deny = SCHEMA_TWO.replace("\"review\"", "\"retained-business-deny\"");
    let candidate = match fixture_case {
        FixturePublication::CapacityBootstrap => armed_rules.as_str(),
        FixturePublication::UnderBusinessDeny => updated_business_deny.as_str(),
        _ => SCHEMA_TWO,
    };
    let tmp = tempfile::tempdir().unwrap();
    let base = ssh.unwrap_or_else(|| tmp.path());
    let primary = base.join("checkout");
    let linked = base.join("linked");
    let bare = base.canonicalize().unwrap().join("exact.git");
    let alternate = base.canonicalize().unwrap().join("alternate.git");
    let remote = bare.to_str().unwrap();
    let other = alternate.to_str().unwrap();
    fs::create_dir(&primary).unwrap();
    git(&primary, ["init", "-q", "-b", "main"]);
    for (name, value) in [
        ("user.name", "Synthetic V2 rule owner"),
        ("user.email", "v2-owner@example.invalid"),
        ("commit.gpgsign", "false"),
    ] {
        git(&primary, ["config", name, value]);
    }
    fs::create_dir_all(primary.join(".ai/governance")).unwrap();
    let baseline = if fixture_case == FixturePublication::MissingOrigin {
        format!(
            r#"schema_version = 2
rules = []
cases = []
[publication_budget]
family = "configured_rule_publication"
capacity = 1
parent_origin = "{digest}"
original_manifest = "{digest}"
original_receipt = "{digest}"
[[publication_budget.members]]
work_item = "{WI}"
grant = "{digest}"
"#,
            digest = cockpit_core::Digest::sha256_bytes(b"fixture absent original"),
        )
    } else if fixture_case == FixturePublication::UnderBusinessDeny {
        SCHEMA_TWO.to_owned()
    } else {
        "schema_version = 2\nrules = []\ncases = []\n".to_owned()
    };
    if fixture_case == FixturePublication::FirstRule {
        fs::write(
            primary.join("README.md"),
            "Synthetic repository before its first rule.\n",
        )
        .unwrap();
        git(&primary, ["add", "--", "README.md"]);
    } else {
        fs::write(primary.join(RULE), &baseline).unwrap();
        git(&primary, ["add", "--", RULE]);
    }
    git(&primary, ["commit", "-qm", "baseline"]);
    let prior = git(&primary, ["rev-parse", "HEAD"]).stdout;
    git(
        &primary,
        ["clone", "-q", "--bare", "--no-local", ".", "../exact.git"],
    );
    git(
        &primary,
        [
            "clone",
            "-q",
            "--bare",
            "--no-local",
            ".",
            "../alternate.git",
        ],
    );
    assert_eq!(bare.canonicalize().unwrap(), bare);
    assert_eq!(alternate.canonicalize().unwrap(), alternate);
    git(&primary, ["remote", "add", "origin", remote]);
    git(
        &primary,
        [
            "fetch",
            "-q",
            "--",
            "../exact.git",
            "+refs/heads/main:refs/remotes/origin/main",
        ],
    );
    assert_eq!(
        git(&primary, ["rev-parse", "refs/remotes/origin/main"]).stdout,
        git(&bare, ["rev-parse", "refs/heads/main"]).stdout
    );
    assert_eq!(
        git(&primary, ["remote", "get-url", "origin"]).stdout,
        format!("{remote}\n").as_bytes()
    );
    attach_with_development_base(
        &primary,
        &DevelopmentBaseSelection {
            remote: "origin".into(),
            branch: "main".into(),
        },
    )
    .unwrap();
    git(
        &primary,
        [
            "worktree",
            "add",
            "-qb",
            "fixture-approved-project-rule",
            "../linked",
            "HEAD",
        ],
    );
    success(&linked, &["attach"]);
    if let Some(fixture) = ssh {
        let url = std::env::var("COCKPIT_SSH_APP_URL").unwrap();
        assert!(cockpit_git::CanonicalSshTarget::parse(&url).is_some());
        assert!(url.split_once('@').unwrap().1.starts_with("127.0.0.1:"));
        fs::copy(fixture.join("known"), fixture.join("active-known")).unwrap();
        git(&linked, ["remote", "set-url", "origin", &url]);
    }
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: cockpit_core::Digest::sha256_bytes(
            &fs::read(crate::stable_fixture_cli::path()).unwrap(),
        ),
    };
    let caller = TaskAuthorizationCaller {
        schema_version: 1,
        actor: "agent:rule-review-fixture".into(),
        authority_source: "conversation:synthetic-v2-owner".into(),
        assurance: AssuranceLevel::SelfDeclared,
    };
    let actions = [
        "checkpoint",
        "run_preflight",
        "run_verification",
        "record_governance_controls",
        cockpit_protocol::FREEZE_LOCAL_CANDIDATE_ACTION,
        PUBLISH_CONFIGURED_PROJECT_RULES_ACTION,
    ];
    start_work_item_with_options(
        &linked,
        WI,
        "Review one configured project rule",
        "Deliver only the exact accepted project rule",
        &[RULE.into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["A1: exact rule is reviewed".into()],
            verification_commands: vec!["git diff --check".into()],
            task_authorization: (!cli).then(|| TaskAuthorizationPolicy {
                schema_version: 1,
                agent_actor: caller.actor.clone(),
                authority_source: caller.authority_source.clone(),
                allowed_actions: actions.map(str::to_owned).to_vec(),
                closeout_actions: vec![],
                expires_at: Some("2099-01-01T00:00:00Z".into()),
                public_target: configured_local_rule_owner_target(&linked),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    let contract_path = linked.join(".ai/work-items/active/WI-RULE-REVIEW.contract.json");
    preflight_work_item_with_runtime_report(&linked, &contract_path, &runtime).unwrap();
    let contract: Value = serde_json::from_slice(&fs::read(&contract_path).unwrap()).unwrap();
    let summary: Value = serde_json::from_slice(
        &fs::read(linked.join(".ai/work-items/active/WI-RULE-REVIEW.summary.json")).unwrap(),
    )
    .unwrap();
    record_work_item_governance_controls_with_runtime(
        &linked,
        WI,
        &json!({"decisionEvidence":{
            "schemaVersion":1,"decisionId":"contract-preflight-review","decision":"confirm_review",
            "workItemId":WI,"repositoryId":repository_id(&linked),
            "contractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
            "preflightDecisionDigest":summary["preflightDecisionDigest"],
            "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
            "recordedAt":"2026-12-07T12:00:00Z","recordedBy":"fixture:local-owner",
            "reason":"Synthetic isolated fixture owner review using the native WI decision route."
        }}),
        &runtime,
    )
    .unwrap();
    checkpoint_work_item_with_caller(&linked, WI, &runtime, (!cli).then_some(&caller)).unwrap();
    fs::create_dir_all(linked.join(".ai/governance")).unwrap();
    fs::write(linked.join(RULE), candidate).unwrap();
    git(&linked, ["add", "--", RULE]);
    cockpit_repository::record_work_item_governance_controls_with_caller(
        &linked, WI, &json!({
            "acceptanceEvidence":[{"acceptanceId":"A1","evidence":[{
                "type":"test","path":RULE,"locator":"synthetic rule fixture controls","verification":"passed"
            }]}],
            "intentAlignment":{"state":"resolved","evidence":[RULE]}
        }), &runtime, (!cli).then_some(&caller),
    ).unwrap();
    let source = cockpit_git::GitRepository::discover(&linked).unwrap();
    assert!(source.local_staged_candidate().is_err());
    assert!(source.local_configured_rule_candidate().is_ok());
    let extra = ".ai/governance/unapproved.toml";
    fs::write(linked.join(extra), "synthetic extra staged file\n").unwrap();
    git(&linked, ["add", "-f", "--", extra]);
    assert!(source.local_configured_rule_candidate().is_err());
    git(&linked, ["restore", "--staged", "--", extra]);
    fs::remove_file(linked.join(extra)).unwrap();
    let invoke = |actor| {
        let snapshot = cockpit_git::GitRepository::discover(&linked)
            .unwrap()
            .snapshot()
            .unwrap();
        submit_configured_local_project_rule(DeclaredVerificationPreflightInput {
            purpose: DeclaredVerificationPurpose::Execute,
            root: &linked,
            work_item_id: WI,
            runtime: &runtime,
            snapshot: &snapshot,
            caller: actor,
        })
    };
    let snapshot = source.snapshot().unwrap();
    if fixture_case == FixturePublication::MissingOrigin {
        let readback = read_configured_rule_review_base(&linked).unwrap();
        assert!(matches!(
            readback,
            ConfiguredRuleReviewBase::Current {
                publication_budget: Some(_),
                ..
            }
        ));
        assert_eq!(
            invoke(Some(&caller)),
            QualifiedLocalRuleSubmission::Refused(
                QualifiedLocalRuleRefusal::BudgetOriginUnverified
            )
        );
        assert_eq!(git(&linked, ["rev-parse", "HEAD"]).stdout, prior);
        assert_eq!(git(&bare, ["rev-parse", "HEAD"]).stdout, prior);
        assert_eq!(git(&alternate, ["rev-parse", "HEAD"]).stdout, prior);
        assert!(
            !source
                .topology()
                .unwrap()
                .common_dir
                .join("cockpit-rule-submissions-v2")
                .exists()
        );
        return;
    }
    assert_eq!(
        submit_configured_local_project_rule(DeclaredVerificationPreflightInput {
            purpose: DeclaredVerificationPurpose::Execute,
            root: &linked,
            work_item_id: "../foreign",
            runtime: &runtime,
            snapshot: &snapshot,
            caller: Some(&caller),
        }),
        QualifiedLocalRuleSubmission::Refused(QualifiedLocalRuleRefusal::MissingSubmissionScope)
    );
    assert_eq!(
        invoke(None),
        QualifiedLocalRuleSubmission::Refused(QualifiedLocalRuleRefusal::MissingSubmissionScope)
    );
    assert_eq!(git(&linked, ["rev-parse", "HEAD"]).stdout, prior);
    git(&linked, ["remote", "set-url", "--push", "origin", other]);
    assert_eq!(
        invoke(Some(&caller)),
        QualifiedLocalRuleSubmission::Refused(
            QualifiedLocalRuleRefusal::CurrentConfiguredTargetUnavailable,
        )
    );
    assert_eq!(git(&bare, ["rev-parse", "HEAD"]).stdout, prior);
    assert_eq!(git(&alternate, ["rev-parse", "HEAD"]).stdout, prior);
    git(&linked, ["config", "--unset-all", "remote.origin.pushurl"]);
    let tree_journal = source
        .topology()
        .unwrap()
        .common_dir
        .join("cockpit-rule-submissions-v2");
    let first_rule_gate = if fixture_case == FixturePublication::FirstRule {
        let exact_prior = std::str::from_utf8(&prior).unwrap().trim();
        assert_eq!(
            read_configured_rule_review_base(&linked).unwrap(),
            ConfiguredRuleReviewBase::NoProjectRules {
                oid: exact_prior.to_owned()
            }
        );
        assert!(
            git(&bare, ["ls-tree", "HEAD", "--", RULE])
                .stdout
                .is_empty()
        );
        let refusal_for_current_staging = || {
            if mcp {
                let result = call_submission_mcp(&linked, json!({"workItemId":WI,"apply":true}));
                assert_eq!(result["isError"], true, "{result}");
                result["structuredContent"].clone()
            } else {
                let result = run(&linked, &["submit-project-rule", "--work-item", WI]);
                assert!(!result.status.success(), "{result:?}");
                serde_json::from_slice(&result.stdout).unwrap()
            }
        };
        let contradictory_case =
            candidate.replace("expect = \"denied\"", "expect = \"review_required\"");
        assert_ne!(contradictory_case, candidate);
        fs::write(linked.join(RULE), contradictory_case).unwrap();
        git(&linked, ["add", "--", RULE]);
        let invalid = refusal_for_current_staging();
        assert_eq!(
            invalid["reason"], "candidate_check_unavailable",
            "{invalid}"
        );
        assert_eq!(git(&linked, ["rev-parse", "HEAD"]).stdout, prior);
        assert_eq!(git(&bare, ["rev-parse", "HEAD"]).stdout, prior);
        assert!(
            !tree_journal.exists(),
            "failed exact rule case reached attempt custody"
        );
        fs::write(linked.join(RULE), candidate).unwrap();
        git(&linked, ["add", "--", RULE]);
        let offline = bare.with_extension("offline");
        fs::rename(&bare, &offline).unwrap();
        fs::write(
            linked.join(RULE),
            "schema_version = 2\nrules = []\ncases = []\n",
        )
        .unwrap();
        assert_eq!(
            git(&linked, ["rev-parse", "refs/remotes/origin/main"]).stdout,
            prior
        );
        assert!(read_configured_rule_review_base(&linked).is_err());
        let refusal = refusal_for_current_staging();
        assert_eq!(
            refusal["reason"], "configured_target_unavailable",
            "{refusal}"
        );
        assert_eq!(git(&linked, ["rev-parse", "HEAD"]).stdout, prior);
        assert_eq!(git(&offline, ["rev-parse", "HEAD"]).stdout, prior);
        assert_eq!(git(&alternate, ["rev-parse", "HEAD"]).stdout, prior);
        assert!(
            git(&offline, ["ls-tree", "HEAD", "--", RULE])
                .stdout
                .is_empty()
        );
        assert!(
            !tree_journal.exists(),
            "unobserved target reached attempt custody"
        );
        fs::rename(&offline, &bare).unwrap();
        fs::write(linked.join(RULE), candidate).unwrap();
        assert_eq!(
            git(&linked, ["show", &format!(":{RULE}")]).stdout,
            candidate.as_bytes()
        );
        let snapshot = source.snapshot().unwrap();
        let review_input = || DeclaredVerificationPreflightInput {
            purpose: DeclaredVerificationPurpose::Execute,
            root: &linked,
            work_item_id: WI,
            runtime: &runtime,
            snapshot: &snapshot,
            caller: None,
        };
        let prepared = cockpit_repository::governance::declared_rule_review::prepare_managed_rule_review_subject(review_input())
            .unwrap().unwrap();
        let reviewed = prepared
            .review_configured_publication_candidates(&review_input())
            .unwrap();
        assert_eq!(reviewed.verified_cases(), 3);
        assert_eq!(reviewed.prior_tip(), exact_prior);
        Some(reviewed.gate_digest().to_owned())
    } else {
        None
    };
    if fixture_case == FixturePublication::UnderBusinessDeny {
        let reserved = candidate.replace("effect = \"publish\"", "effect = \"rule_maintenance\"");
        fs::write(linked.join(RULE), reserved).unwrap();
        git(&linked, ["add", "--", RULE]);
        let rejected = if mcp {
            let result = call_submission_mcp(&linked, json!({"workItemId":WI,"apply":true}));
            assert_eq!(result["isError"], true, "{result}");
            result["structuredContent"].clone()
        } else {
            let result = run(&linked, &["submit-project-rule", "--work-item", WI]);
            assert!(!result.status.success(), "{result:?}");
            serde_json::from_slice(&result.stdout).unwrap()
        };
        assert_eq!(
            rejected["reason"], "rule_maintenance_reserved",
            "{rejected}"
        );
        assert_eq!(rejected["effect"], "rule_maintenance", "{rejected}");
        assert_eq!(git(&linked, ["rev-parse", "HEAD"]).stdout, prior);
        assert_eq!(git(&bare, ["rev-parse", "HEAD"]).stdout, prior);
        assert_eq!(
            git(&bare, ["show", &format!("HEAD:{RULE}")]).stdout,
            baseline.as_bytes()
        );
        assert!(
            !tree_journal.exists(),
            "reserved admin rule reached attempt custody"
        );
        fs::write(linked.join(RULE), candidate).unwrap();
        git(&linked, ["add", "--", RULE]);
    }
    let local_endpoint = configured_local_rule_owner_target(&linked);
    if fixture_case == FixturePublication::ReceiptUnavailable {
        let endpoint = local_endpoint.as_ref().unwrap();
        let operation = cockpit_protocol::digest_json(&json!([
            "configured-project-rule-send-v2",
            repository_id(&linked),
            endpoint.repository,
            cockpit_core::Digest::sha256_bytes(endpoint.base_branch.as_bytes()),
            std::str::from_utf8(&prior).unwrap().trim(),
            cockpit_core::Digest::sha256_bytes(candidate.as_bytes()),
        ]))
        .unwrap();
        fs::create_dir_all(tree_journal.join(format!(
            "{}.attempt.confirmed",
            operation.as_str().strip_prefix("sha256:").unwrap()
        )))
        .unwrap();
        approve_waiting_change(&linked);
        let args = ["submit-project-rule", "--work-item", WI];
        let first = run(&linked, &args);
        assert!(!first.status.success());
        let report: Value = serde_json::from_slice(&first.stdout).unwrap();
        assert_eq!(report["reason"], "submission_outcome_unconfirmed");
        let current = git(&bare, ["rev-parse", "HEAD"]).stdout;
        assert_ne!(current, prior);
        assert_eq!(
            git(
                &bare,
                [
                    "rev-list",
                    "--count",
                    &format!("{}..HEAD", std::str::from_utf8(&prior).unwrap().trim())
                ]
            )
            .stdout,
            b"1\n"
        );
        assert_eq!(
            git(&bare, ["show", &format!("HEAD:{RULE}")]).stdout,
            candidate.as_bytes()
        );
        assert!(!run(&linked, &args).status.success());
        assert_eq!(git(&bare, ["rev-parse", "HEAD"]).stdout, current);
        assert_eq!(git(&alternate, ["rev-parse", "HEAD"]).stdout, prior);
        assert_eq!(fs::read_dir(&tree_journal).unwrap().count(), 2);
        return;
    }
    let revision = if let Some(fixture) = ssh {
        let invoke_refusal = || {
            if mcp {
                let result = call_submission_mcp(&linked, json!({"workItemId":WI,"apply":true}));
                assert_eq!(result["isError"], true, "{result}");
                result["structuredContent"].clone()
            } else {
                let outcome = run(&linked, &["submit-project-rule", "--work-item", WI]);
                assert!(!outcome.status.success());
                serde_json::from_slice::<Value>(&outcome.stdout).unwrap()
            }
        };
        let assert_unchanged = || {
            assert_eq!(git(&linked, ["rev-parse", "HEAD"]).stdout, prior);
            assert_eq!(git(&bare, ["rev-parse", "HEAD"]).stdout, prior);
            assert!(!fixture.join("sends").exists());
        };
        fs::copy(fixture.join("wrong-known"), fixture.join("active-known")).unwrap();
        assert_eq!(invoke_refusal()["reason"], "configured_target_unavailable");
        assert_unchanged();
        fs::copy(fixture.join("known"), fixture.join("active-known")).unwrap();
        fs::write(fixture.join("no-agent"), "").unwrap();
        assert_eq!(invoke_refusal()["reason"], "configured_target_unavailable");
        assert_unchanged();
        fs::remove_file(fixture.join("no-agent")).unwrap();
        git(&bare, ["symbolic-ref", "HEAD", "refs/heads/fixture-other"]);
        git(
            &bare,
            [
                "update-ref",
                "refs/heads/fixture-other",
                std::str::from_utf8(&prior).unwrap().trim(),
            ],
        );
        git(&bare, ["update-ref", "-d", "refs/heads/main"]);
        assert_eq!(invoke_refusal()["reason"], "configured_target_unavailable");
        assert_unchanged();
        git(
            &bare,
            [
                "update-ref",
                "refs/heads/main",
                std::str::from_utf8(&prior).unwrap().trim(),
            ],
        );
        git(&bare, ["symbolic-ref", "HEAD", "refs/heads/main"]);
        approve_waiting_change(&linked);
        if mcp {
            let result = call_submission_mcp(&linked, json!({"workItemId":WI,"apply":true}));
            assert_eq!(result["isError"], false, "{result}");
            let report = &result["structuredContent"];
            assert_eq!(report["state"], "published");
            assert_eq!(report["hostAccessControl"], false);
            assert_eq!(report["projectRuleActivation"], false);
            assert_eq!(
                report["projectRuleActivationStatus"],
                "not_verified_by_this_route"
            );
            report["revision"].as_str().unwrap().to_owned()
        } else {
            let output = success(&linked, &["submit-project-rule", "--work-item", WI]);
            let report: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(report["state"], "published");
            assert_eq!(report["hostAccessControl"], false);
            assert_eq!(report["projectRuleActivation"], false);
            assert_eq!(
                report["projectRuleActivationStatus"],
                "not_verified_by_this_route"
            );
            report["revision"].as_str().unwrap().to_owned()
        }
    } else if mcp {
        for arguments in [
            json!({"workItemId":WI}),
            json!({"workItemId":WI,"apply":false}),
            json!({"workItemId":WI,"apply":true,"taskCaller":caller}),
        ] {
            let refusal = call_submission_mcp(&linked, arguments);
            assert_eq!(refusal["isError"], true);
            assert_eq!(git(&linked, ["rev-parse", "HEAD"]).stdout, prior);
            assert_eq!(git(&bare, ["rev-parse", "HEAD"]).stdout, prior);
        }
        let waiting = call_submission_mcp(&linked, json!({"workItemId":WI,"apply":true}));
        assert_eq!(waiting["isError"], true, "{waiting}");
        let pending = &waiting["structuredContent"];
        assert_eq!(pending["state"], "awaiting_approval", "{pending}");
        record_approval(&linked, pending["request"].as_str().unwrap());
        let result = call_submission_mcp(&linked, json!({"workItemId":WI,"apply":true}));
        assert_eq!(result["isError"], false, "{result}");
        let report = &result["structuredContent"];
        assert_eq!(report["state"], "published");
        assert_eq!(report["hostAccessControl"], false);
        assert_eq!(report["projectRuleActivation"], false);
        assert_eq!(
            report["projectRuleActivationStatus"],
            "not_verified_by_this_route"
        );
        if fixture_case == FixturePublication::UnderBusinessDeny {
            assert_eq!(report["effect"], "rule_maintenance");
            assert_eq!(report["ordinaryPublishAuthorityGranted"], false);
        }
        report["revision"].as_str().unwrap().to_owned()
    } else if cli {
        let bad = run(
            &linked,
            &["submit-project-rule", "--work-item", "../foreign"],
        );
        assert!(!bad.status.success());
        let report: Value = serde_json::from_slice(&bad.stdout).unwrap();
        assert_eq!(report["reason"], "invalid_work_item");
        assert_eq!(git(&linked, ["rev-parse", "HEAD"]).stdout, prior);
        assert_eq!(git(&bare, ["rev-parse", "HEAD"]).stdout, prior);
        git(&linked, ["remote", "set-url", "--push", "origin", other]);
        let wrong_target = run(&linked, &["submit-project-rule", "--work-item", WI]);
        assert!(!wrong_target.status.success());
        let report: Value = serde_json::from_slice(&wrong_target.stdout).unwrap();
        assert_eq!(report["reason"], "configured_target_unavailable");
        assert_eq!(git(&linked, ["rev-parse", "HEAD"]).stdout, prior);
        assert_eq!(git(&bare, ["rev-parse", "HEAD"]).stdout, prior);
        assert_eq!(git(&alternate, ["rev-parse", "HEAD"]).stdout, prior);
        git(&linked, ["config", "--unset-all", "remote.origin.pushurl"]);
        approve_waiting_change(&linked);
        let global = base.join("unexpected-global-config");
        fs::write(&global, "").unwrap();
        let overridden = run_command(&linked, &["submit-project-rule", "--work-item", WI])
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", global)
            .output()
            .unwrap();
        assert!(!overridden.status.success());
        let report: Value = serde_json::from_slice(&overridden.stdout).unwrap();
        assert_eq!(report["reason"], "local_commit_unavailable");
        for root in [&linked, &bare, &alternate] {
            assert_eq!(git(root, ["rev-parse", "HEAD"]).stdout, prior);
        }
        let output = success(&linked, &["submit-project-rule", "--work-item", WI]);
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["state"], "published");
        assert_eq!(report["hostAccessControl"], false);
        assert_eq!(report["projectRuleActivation"], false);
        assert_eq!(
            report["projectRuleActivationStatus"],
            "not_verified_by_this_route"
        );
        if fixture_case == FixturePublication::UnderBusinessDeny {
            assert_eq!(report["effect"], "rule_maintenance");
            assert_eq!(report["ordinaryPublishAuthorityGranted"], false);
        }
        report["revision"].as_str().unwrap().to_owned()
    } else {
        let omitted = run(&linked, &["submit-project-rule", "--work-item", WI]);
        assert!(!omitted.status.success());
        let report: Value = serde_json::from_slice(&omitted.stdout).unwrap();
        assert_eq!(report["reason"], "ordinary_work_item_required");
        assert_eq!(git(&linked, ["rev-parse", "HEAD"]).stdout, prior);
        assert_eq!(git(&bare, ["rev-parse", "HEAD"]).stdout, prior);
        assert_eq!(git(&alternate, ["rev-parse", "HEAD"]).stdout, prior);
        let mcp_denied = call_submission_mcp(&linked, json!({"workItemId":WI,"apply":true}));
        assert_eq!(mcp_denied["isError"], true);
        assert_eq!(mcp_denied["structuredContent"]["reason"], report["reason"]);
        assert_eq!(git(&linked, ["rev-parse", "HEAD"]).stdout, prior);
        assert_eq!(git(&bare, ["rev-parse", "HEAD"]).stdout, prior);
        let waiting = invoke(Some(&caller));
        let QualifiedLocalRuleSubmission::AwaitingApproval(pending) = waiting else {
            panic!("the delegated change did not wait for a decision: {waiting:?}");
        };
        record_approval(&linked, &pending.request);
        let actual = invoke(Some(&caller));
        let QualifiedLocalRuleSubmission::Published(revision) = actual else {
            panic!(
                "the actual v2 phase did not publish: {actual:?}; summary={}",
                fs::read_to_string(
                    linked.join(".ai/work-items/active/WI-RULE-REVIEW.summary.json")
                )
                .unwrap()
            );
        };
        revision
    };
    assert_eq!(
        git(&linked, ["rev-parse", "HEAD"]).stdout,
        format!("{revision}\n").as_bytes()
    );
    assert_eq!(
        git(&bare, ["rev-parse", "HEAD"]).stdout,
        format!("{revision}\n").as_bytes()
    );
    assert_eq!(
        git(&bare, ["show", &format!("{revision}:{RULE}")]).stdout,
        candidate.as_bytes()
    );
    assert_eq!(git(&alternate, ["rev-parse", "HEAD"]).stdout, prior);
    if fixture_case == FixturePublication::FirstRule {
        let exact_prior = std::str::from_utf8(&prior).unwrap().trim();
        assert_eq!(
            git(
                &bare,
                ["rev-list", "--count", &format!("{exact_prior}..HEAD")]
            )
            .stdout,
            b"1\n"
        );
        assert_eq!(
            git(&bare, ["diff", "--name-status", exact_prior, "HEAD"]).stdout,
            format!("A\t{RULE}\n").as_bytes()
        );
        assert!(matches!(
            read_configured_rule_review_base(&linked),
            Ok(ConfiguredRuleReviewBase::Current { oid, rules_digest, .. })
                if oid == revision && rules_digest == cockpit_core::Digest::sha256_bytes(candidate.as_bytes())
        ));
    }
    if let Some(fixture) = ssh {
        assert_eq!(
            fs::read_to_string(fixture.join("sends"))
                .unwrap()
                .lines()
                .count(),
            1
        );
        let duplicate = call_submission_mcp(&linked, json!({"workItemId":WI,"apply":true}));
        assert_eq!(duplicate["isError"], true);
        assert_eq!(
            fs::read_to_string(fixture.join("sends"))
                .unwrap()
                .lines()
                .count(),
            1
        );
        let git_common = source.topology().unwrap().common_dir;
        assert_eq!(
            fs::read_dir(git_common.join("cockpit-rule-submissions-v2"))
                .unwrap()
                .filter(|entry| entry.as_ref().is_ok_and(|entry| entry
                    .path()
                    .extension()
                    .is_some_and(|ext| ext == "attempt")))
                .count(),
            1
        );
    }
    let files = fs::read_dir(&tree_journal)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "confirmed"))
        .collect::<Vec<_>>();
    if cli || mcp {
        let [path] = files.as_slice() else {
            panic!("one immutable confirmation required: {files:?}");
        };
        let verified: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(verified["kind"], "configured-project-rule-confirmed-v1");
        assert_eq!(verified["repository"], repository_id(&linked).as_str());
        assert_eq!(verified["workItem"], WI);
        assert_eq!(
            verified["previous"],
            std::str::from_utf8(&prior).unwrap().trim()
        );
        assert_eq!(verified["current"], revision);
        assert_eq!(
            verified["tree"],
            std::str::from_utf8(&git(&bare, ["rev-parse", "HEAD^{tree}"]).stdout)
                .unwrap()
                .trim()
        );
        assert_eq!(
            verified["exactRule"],
            cockpit_core::Digest::sha256_bytes(candidate.as_bytes()).as_str()
        );
        assert_eq!(verified["runtime"], runtime.runtime_digest.as_str());
        if let Some(expected) = &first_rule_gate {
            assert_eq!(verified["gate"], expected.as_str());
        }
        assert_eq!(
            verified["reference"],
            cockpit_core::Digest::sha256_bytes(b"refs/heads/main").as_str()
        );
        if let Some(endpoint) = local_endpoint {
            assert_eq!(verified["endpoint"], endpoint.repository);
        }
        assert_eq!(
            fs::read(path.with_extension("")).unwrap(),
            verified["operation"].as_str().unwrap().as_bytes()
        );
    } else {
        assert!(
            files.is_empty(),
            "tip-only delegated reads do not emit an exact receipt"
        );
    }
    assert!(matches!(
        read_configured_rule_review_base(&linked).unwrap(),
        ConfiguredRuleReviewBase::Current { oid, rules_digest, .. }
            if oid == revision && rules_digest == cockpit_core::Digest::sha256_bytes(candidate.as_bytes())
    ));
    if fixture_case == FixturePublication::CapacityBootstrap {
        let outcome = run(&linked, &["submit-project-rule", "--work-item", WI]);
        assert!(!outcome.status.success());
        let report: Value = serde_json::from_slice(&outcome.stdout).unwrap();
        // This Work Item is bound to the tip it already replaced.
        assert_eq!(report["reason"], "candidate_check_unavailable");
        let count = format!("{}..HEAD", std::str::from_utf8(&prior).unwrap().trim());
        assert_eq!(git(&bare, ["rev-list", "--count", &count]).stdout, b"1\n");
    }
}

#[path = "rule_review_execution/branch_publication.rs"]
mod branch_publication;
#[path = "rule_review_execution/rule_retention.rs"]
mod rule_retention;
