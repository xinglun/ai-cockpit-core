mod rendezvous;

use super::*;
use crate::mac_case_trace::{Case, Outcome, Role, Stage, Trace};
use crate::{
    CoordinationStore, WorkItemStartOptions, attach, attach_with_development_base,
    checkpoint_work_item_with_caller, preflight_work_item_with_runtime_report,
    prepare_task_authorization_batch_manifest, record_task_authorization_batch_review,
    record_work_item_governance_controls_with_caller,
    record_work_item_governance_controls_with_runtime, repository_id, start_work_item_with_options,
};
use cockpit_protocol::{
    AssuranceLevel, COLLABORATION_CAPABILITY, CollaborationDeclaration, DevelopmentBaseSelection,
    FREEZE_LOCAL_CANDIDATE_ACTION, RuntimeCapabilityBinding, RuntimeContext,
    TaskAuthorizationBatchBudget, TaskAuthorizationBatchDecision,
    TaskAuthorizationBatchMemberRequest, TaskAuthorizationBatchRequest,
    TaskAuthorizationBatchReview, TaskAuthorizationCaller, TaskAuthorizationPolicy,
    WorktreeRegistration,
};
use serde_json::{Value, json};
use std::{
    fs,
    process::Command,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

const RULE: &str = PROJECT_RULE_DRAFT_PATH;
const EMPTY: &str = "schema_version = 2\nrules = []\ncases = []\n";

const CHILD_MODE: &str = "COCKPIT_CAPACITY_NATIVE_TEST_CHILD";
const ISOLATED_GLOBAL_CONFIG: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };

enum CapacityFixtureProcess {
    Parent,
    Native,
    UnexpectedGitOverride,
}

fn capacity_fixture_process(
    test: &str,
    exercise_override_refusal: bool,
    case: Case,
) -> CapacityFixtureProcess {
    use CapacityFixtureProcess as Case;
    match std::env::var(CHILD_MODE).as_deref() {
        Ok("native") => return Case::Native,
        Ok("override") => return Case::UnexpectedGitOverride,
        Err(std::env::VarError::NotPresent) => {}
        _ => panic!("invalid capacity fixture process"),
    }

    let home = tempfile::tempdir().unwrap();
    let exact = format!("{}::{test}", module_path!().split_once("::").unwrap().1);
    let fixture_overrides = std::env::var("GIT_CONFIG_NOSYSTEM").as_deref() == Ok("1")
        && std::env::var("GIT_CONFIG_GLOBAL").as_deref() == Ok(ISOLATED_GLOBAL_CONFIG);
    let fixture_file_transport = std::env::var("GIT_ALLOW_PROTOCOL").as_deref() == Ok("file");
    let child = |mode: &str| {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", &exact, "--nocapture"])
            .env(CHILD_MODE, mode)
            .env("HOME", home.path())
            .env("USERPROFILE", home.path())
            .env("XDG_CONFIG_HOME", home.path());
        if fixture_overrides {
            command
                .env_remove("GIT_CONFIG_NOSYSTEM")
                .env_remove("GIT_CONFIG_GLOBAL");
        }
        if fixture_file_transport {
            command.env_remove("GIT_ALLOW_PROTOCOL");
        }
        command
    };
    let require_pass = |command: Command, role: Role| {
        let trace = Trace::new(case, role);
        trace.enter(Stage::ObserveChild);
        let result = cockpit_git::with_observation_deadline(
            Instant::now() + Duration::from_secs(if exercise_override_refusal { 300 } else { 420 }),
            || cockpit_git::observation_output(command),
        );
        trace.returned(
            Stage::ObserveChild,
            match &result {
                Ok(report) if report.success => Outcome::Ok,
                Ok(_) => Outcome::ChildNonSuccess,
                Err(cockpit_git::GitError::CommandTimeout { .. }) => Outcome::Deadline,
                Err(cockpit_git::GitError::OutputPipeCloseTimeout { .. }) => Outcome::DrainDeadline,
                Err(cockpit_git::GitError::OutputLimitExceeded { .. }) => Outcome::OutputLimit,
                Err(_) => Outcome::ObserverFailed,
            },
        );
        let result = result.expect("bounded native capacity fixture child");
        trace.relay_child(&result.stderr);
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.success && stdout.contains("1 passed; 0 failed; 0 ignored;"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    require_pass(child("native"), Role::Native);
    if exercise_override_refusal {
        let overridden = home.path().join("synthetic-empty-global-config");
        fs::write(&overridden, []).unwrap();
        let mut misplaced_config = child("override");
        misplaced_config
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", overridden);
        require_pass(misplaced_config, Role::ConfigRefusal);
        let mut altered_identity = child("override");
        altered_identity.env("GIT_AUTHOR_NAME", "Synthetic Alternate Author");
        require_pass(altered_identity, Role::IdentityRefusal);
    }
    Case::Parent
}

fn git(root: &Path, args: &[&str]) -> String {
    let result = Command::new("git")
        .current_dir(root)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", ISOLATED_GLOBAL_CONFIG)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn sibling_git_operand(primary: &Path, sibling: &Path) -> String {
    assert_eq!(primary.parent(), sibling.parent());
    format!("../{}", sibling.file_name().unwrap().to_str().unwrap())
}

fn add_tree(primary: &Path, root: &Path, name: &str, base: &str) {
    let sibling = sibling_git_operand(primary, root);
    git(primary, &["worktree", "add", "-qb", name, &sibling, base]);
    assert_eq!(root.canonicalize().unwrap(), root);
    let top_level = git(root, &["rev-parse", "--show-toplevel"]);
    assert_eq!(Path::new(&top_level).canonicalize().unwrap(), root);
    attach(root).unwrap();
}

fn clone_bare_receiver(primary: &Path, source: &str, receiver: &Path) {
    let sibling = sibling_git_operand(primary, receiver);
    git(
        primary,
        &["clone", "-q", "--bare", "--no-local", source, &sibling],
    );
    assert_eq!(receiver.canonicalize().unwrap(), receiver);
    assert_eq!(
        git(receiver, &["rev-parse", "--is-bare-repository"]),
        "true"
    );
}

fn add_canonical_receiver_remote(primary: &Path, remote: &str, receiver: &Path) {
    assert_eq!(receiver.canonicalize().unwrap(), receiver);
    let bound = receiver.to_str().unwrap();
    git(primary, &["remote", "add", remote, bound]);
    assert_eq!(git(primary, &["remote", "get-url", remote]), bound);
    assert_eq!(
        git(primary, &["remote", "get-url", "--push", remote]),
        bound
    );
}

fn fetch_fixture_receiver(primary: &Path, remote: &str, receiver: &Path, branch: &str) {
    let bound = receiver.to_str().unwrap();
    assert_eq!(git(primary, &["remote", "get-url", remote]), bound);
    let source = format!("refs/heads/{branch}");
    let tracking = format!("refs/remotes/{remote}/{branch}");
    let refspec = format!("+{source}:{tracking}");
    let operand = sibling_git_operand(primary, receiver);
    git(primary, &["fetch", "-q", "--", &operand, &refspec]);
    assert_eq!(
        git(primary, &["rev-parse", &tracking]),
        git(receiver, &["rev-parse", &source])
    );
    assert_eq!(git(primary, &["remote", "get-url", remote]), bound);
}

fn owner(
    root: &Path,
    wi: &str,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
) {
    start_work_item_with_options(
        root,
        wi,
        "review configured rules",
        "review exactly one rule file",
        &[RULE.into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["A1: exact candidate verified".into()],
            verification_commands: vec!["git diff --check".into()],
            task_authorization: caller.map(|caller| TaskAuthorizationPolicy {
                schema_version: 1,
                agent_actor: caller.actor.clone(),
                authority_source: caller.authority_source.clone(),
                allowed_actions: [
                    "checkpoint",
                    "run_preflight",
                    "run_verification",
                    "record_governance_controls",
                    FREEZE_LOCAL_CANDIDATE_ACTION,
                    PUBLISH_CONFIGURED_PROJECT_RULES_ACTION,
                ]
                .map(str::to_owned)
                .to_vec(),
                closeout_actions: vec![],
                expires_at: Some("2099-01-01T00:00:00Z".into()),
                public_target: configured_local_rule_owner_target(root),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    let path = root.join(format!(".ai/work-items/active/{wi}.contract.json"));
    preflight_work_item_with_runtime_report(root, &path, runtime).unwrap();
    let contract: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let summary: Value = serde_json::from_slice(
        &fs::read(root.join(format!(".ai/work-items/active/{wi}.summary.json"))).unwrap(),
    )
    .unwrap();
    record_work_item_governance_controls_with_runtime(
        root,
        wi,
        &json!({"decisionEvidence":{
            "schemaVersion":1,"decisionId":"contract-preflight-review","decision":"confirm_review",
            "workItemId":wi,"repositoryId":repository_id(root),
            "contractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
            "preflightDecisionDigest":summary["preflightDecisionDigest"],
            "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
            "recordedAt":"2026-12-07T12:00:00Z","recordedBy":"fixture:local-owner",
            "reason":"Synthetic evidence from the real workflow."
        }}),
        runtime,
    )
    .unwrap();
    checkpoint_work_item_with_caller(root, wi, runtime, caller).unwrap();
}

fn stage(
    root: &Path,
    wi: &str,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
    rules: &str,
) {
    fs::write(root.join(RULE), rules).unwrap();
    git(root, &["add", "--", RULE]);
    record_work_item_governance_controls_with_caller(root, wi, &json!({
        "acceptanceEvidence":[{"acceptanceId":"A1","evidence":[{"type":"test","path":RULE,"locator":"fixture","verification":"passed"}]}],
        "intentAlignment":{"state":"resolved","evidence":[RULE]}
    }), runtime, caller).unwrap();
}

fn submit(
    root: &Path,
    wi: &str,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
) -> QualifiedLocalRuleSubmission {
    let snapshot = GitRepository::discover(root).unwrap().snapshot().unwrap();
    let input = DeclaredVerificationPreflightInput {
        purpose: DeclaredVerificationPurpose::Execute,
        root,
        work_item_id: wi,
        runtime,
        snapshot: &snapshot,
        caller,
    };
    if caller.is_some() {
        submit_configured_local_project_rule(input)
    } else {
        submit_configured_ordinary_project_rule(input)
    }
}

fn initialize_receiver(primary: &Path, receiver: &Path) {
    fs::create_dir(primary).unwrap();
    git(primary, &["init", "-qb", "main"]);
    git(primary, &["config", "user.name", "Synthetic Owner"]);
    git(primary, &["config", "user.email", "owner@example.invalid"]);
    git(primary, &["config", "commit.gpgsign", "false"]);
    fs::create_dir_all(primary.join(".ai/governance")).unwrap();
    fs::write(primary.join(RULE), EMPTY).unwrap();
    git(primary, &["add", "--", RULE]);
    git(primary, &["commit", "-qm", "baseline"]);
    clone_bare_receiver(primary, ".", receiver);
    add_canonical_receiver_remote(primary, "origin", receiver);
    fetch_fixture_receiver(primary, "origin", receiver, "main");
    attach_with_development_base(
        primary,
        &DevelopmentBaseSelection {
            remote: "origin".into(),
            branch: "main".into(),
        },
    )
    .unwrap();
}

fn submission_outcome(value: &QualifiedLocalRuleSubmission) -> Outcome {
    match value {
        QualifiedLocalRuleSubmission::Published(_) => Outcome::Published,
        QualifiedLocalRuleSubmission::Refused(_) => Outcome::Refused,
        QualifiedLocalRuleSubmission::AwaitingObservation => Outcome::Awaiting,
    }
}

fn ordinary_submission_outcome(value: &QualifiedLocalRuleSubmission) -> Outcome {
    use crate::final_effect_authority::FinalEffectAuthorityRefusal;
    use QualifiedLocalRuleRefusal as Reason;
    let QualifiedLocalRuleSubmission::Refused(reason) = value else {
        return submission_outcome(value);
    };
    match reason {
        Reason::MissingSubmissionScope => Outcome::RefusedMissingSubmissionScope,
        Reason::CandidateGateUnavailable => Outcome::RefusedCandidateGateUnavailable,
        Reason::ProjectCannotControlRuleMaintenance => Outcome::RefusedReservedMaintenance,
        Reason::BudgetOriginUnverified => Outcome::RefusedBudgetOriginUnverified,
        Reason::BudgetEffectUnavailable => Outcome::RefusedBudgetEffectUnavailable,
        Reason::BudgetExhausted => Outcome::RefusedBudgetExhausted,
        Reason::CurrentConfiguredTargetUnavailable => {
            Outcome::RefusedCurrentConfiguredTargetUnavailable
        }
        Reason::LocalCommitUnavailable => Outcome::RefusedLocalCommitUnavailable,
        Reason::NativeRuleCommitDeclined(_) => Outcome::RefusedNativeRuleCommitDeclined,
        Reason::FinalCommitUnverified => Outcome::RefusedFinalCommitUnverified,
        Reason::AttemptJournalUnavailable => Outcome::RefusedAttemptJournalUnavailable,
        Reason::DestinationChanged => Outcome::RefusedDestinationChanged,
        Reason::CurrentAuthority(FinalEffectAuthorityRefusal::Unavailable) => {
            Outcome::RefusedCurrentAuthorityUnavailable
        }
        Reason::CurrentAuthority(FinalEffectAuthorityRefusal::Changed) => {
            Outcome::RefusedCurrentAuthorityChanged
        }
    }
}

#[test]
fn changed_ordinary_contract_at_transport_refuses_without_sending() {
    let fixture = capacity_fixture_process(
        "changed_ordinary_contract_at_transport_refuses_without_sending",
        true,
        Case::Ordinary,
    );
    if matches!(fixture, CapacityFixtureProcess::Parent) {
        return;
    }

    let trace = Trace::new(Case::Ordinary, Role::Leaf);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let primary = root.join("primary");
    let remote = root.join("receiver.git");
    let work = root.join("work");
    trace.call(Stage::Receiver, || initialize_receiver(&primary, &remote));
    let prior = git(&remote, &["rev-parse", "HEAD"]);
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"synthetic final transport ordinary authority"),
    };
    const WI: &str = "WI-FINAL-TRANSPORT";
    trace.call(Stage::Candidate, || {
        add_tree(&primary, &work, "candidate", "HEAD");
        owner(&work, WI, &runtime, None);
        stage(&work, WI, &runtime, None, &format!("{EMPTY}\n"));
    });
    if matches!(fixture, CapacityFixtureProcess::UnexpectedGitOverride) {
        let declined = trace.classified(
            Stage::Submission,
            || submit(&work, WI, &runtime, None),
            submission_outcome,
        );
        trace.enter(Stage::Readback);
        assert!(
            matches!(&declined, QualifiedLocalRuleSubmission::Refused(
                QualifiedLocalRuleRefusal::NativeRuleCommitDeclined(reason)
            ) if reason.contains("Git environment overrides require the established external Git workflow")),
            "{declined:?}",
        );
        assert_eq!(git(&remote, &["rev-parse", "HEAD"]), prior);
        assert_eq!(git(&work, &["rev-parse", "HEAD"]), prior);
        trace.returned(Stage::Readback, Outcome::Ok);
        return;
    }
    let path = work.join(format!(".ai/work-items/active/{WI}.contract.json"));
    let original = fs::read(&path).unwrap();
    let remote_at_transport = remote.clone();
    let work_at_transport = work.clone();
    crate::governance::runtime::ordinary_git::PRE_RULE_TRANSPORT_TEST_HOOK.with(|hook| {
        let prior = prior.clone();
        *hook.borrow_mut() = Some(Box::new(move || {
            trace.enter(Stage::TransportCheck);
            assert_eq!(git(&remote_at_transport, &["rev-parse", "HEAD"]), prior);
            assert_ne!(git(&work_at_transport, &["rev-parse", "HEAD"]), prior);
            let mut stored: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            stored["authority"] = json!("missing");
            fs::write(&path, serde_json::to_vec(&stored).unwrap()).unwrap();
            trace.returned(Stage::TransportCheck, Outcome::Ok);
        }));
    });
    assert_eq!(
        trace.classified(
            Stage::Submission,
            || submit(&work, WI, &runtime, None),
            ordinary_submission_outcome
        ),
        QualifiedLocalRuleSubmission::AwaitingObservation
    );
    trace.enter(Stage::Readback);
    assert_eq!(git(&remote, &["rev-parse", "HEAD"]), prior);
    assert_eq!(
        git(&remote, &["show", &format!("HEAD:{RULE}")]),
        EMPTY.trim_end()
    );
    let journal = GitRepository::discover(&work)
        .unwrap()
        .topology()
        .unwrap()
        .common_dir
        .join("cockpit-rule-submissions-v2");
    let names = fs::read_dir(journal)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect::<Vec<_>>();
    assert_eq!(
        names.len(),
        1,
        "keep only the original attempt fence: {names:?}"
    );
    assert_ne!(
        fs::read(work.join(format!(".ai/work-items/active/{WI}.contract.json"))).unwrap(),
        original
    );
    trace.returned(Stage::Readback, Outcome::Ok);
}

#[test]
fn fresh_authorized_children_share_a_real_capacity_send_after_real_bootstrap() {
    match capacity_fixture_process(
        "fresh_authorized_children_share_a_real_capacity_send_after_real_bootstrap",
        false,
        Case::Capacity,
    ) {
        CapacityFixtureProcess::Parent => return,
        CapacityFixtureProcess::Native => {}
        CapacityFixtureProcess::UnexpectedGitOverride => panic!("unexpected capacity fixture case"),
    }
    let trace = Trace::new(Case::Capacity, Role::Leaf);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let primary = root.join("primary");
    let receiver = root.join("receiver.git");
    let issuer = root.join("issuer");
    let child_a = root.join("child-a");
    let child_b = root.join("child-b");
    trace.call(Stage::Receiver, || initialize_receiver(&primary, &receiver));
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"synthetic native runtime"),
    };
    add_tree(&primary, &issuer, "issuer", "HEAD");
    owner(&issuer, "WI-ISSUER", &runtime, None);
    let capacity = format!(
        "{EMPTY}\n[publication_budget]\nfamily = \"configured_rule_publication\"\ncapacity = 1\nparent_origin = \"{}\"\n",
        Digest::sha256_bytes(b"reviewed parent")
    );
    stage(&issuer, "WI-ISSUER", &runtime, None, &capacity);
    let issued = trace.classified(
        Stage::Bootstrap,
        || submit(&issuer, "WI-ISSUER", &runtime, None),
        ordinary_submission_outcome,
    );
    let QualifiedLocalRuleSubmission::Published(armed_tip) = issued else {
        panic!("bootstrap refused: {issued:?}")
    };
    assert_eq!(git(&receiver, &["rev-parse", "HEAD"]), armed_tip);
    fetch_fixture_receiver(&primary, "origin", &receiver, "main");
    let binding = RuntimeCapabilityBinding {
        schema_version: 1,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        capability: COLLABORATION_CAPABILITY.into(),
    };
    let store =
        CoordinationStore::open(&GitRepository::discover(&primary).unwrap(), binding.clone())
            .unwrap();
    let caller = |wi: &str| TaskAuthorizationCaller {
        schema_version: 1,
        actor: format!("agent:{wi}"),
        authority_source: format!("conversation:owner-{wi}"),
        assurance: AssuranceLevel::SelfDeclared,
    };
    let a = caller("WI-A");
    let b = caller("WI-B");
    for (child, name, wi, caller) in [
        (&child_a, "child-a", "WI-A", &a),
        (&child_b, "child-b", "WI-B", &b),
    ] {
        add_tree(&primary, child, name, &armed_tip);
        owner(child, wi, &runtime, Some(caller));
        let checked = child.join(format!(".ai/work-items/active/{wi}.contract.json"));
        let contract: Value = serde_json::from_slice(&fs::read(checked).unwrap()).unwrap();
        let topology = GitRepository::discover(child).unwrap().topology().unwrap();
        store
            .register(WorktreeRegistration {
                schema_version: 1,
                repository_id: repository_id(child),
                work_item_id: wi.into(),
                contract_digest: cockpit_protocol::digest_json(&contract).unwrap(),
                worktree_path: topology.worktree_path.to_str().unwrap().into(),
                branch: topology.branch.unwrap(),
                head: topology.head.unwrap(),
                generation: 1,
                declaration: CollaborationDeclaration::default(),
                runtime: binding.clone(),
                environment: None,
            })
            .unwrap();
    }
    let request = TaskAuthorizationBatchRequest {
        schema_version: 1,
        repository_id: repository_id(&primary).to_string(),
        members: ["WI-A", "WI-B"]
            .map(|wi| TaskAuthorizationBatchMemberRequest {
                work_item_id: wi.into(),
                actions: vec![PUBLISH_CONFIGURED_PROJECT_RULES_ACTION.into()],
                expires_at: "2098-01-01T00:00:00Z".into(),
                budget: TaskAuthorizationBatchBudget {
                    start_quota: 1,
                    retry_budget_by_check: Default::default(),
                },
            })
            .to_vec(),
    };
    trace.enter(Stage::Review);
    let manifest = prepare_task_authorization_batch_manifest(&primary, &request, &runtime).unwrap();
    let review = TaskAuthorizationBatchReview {
        schema_version: 1,
        repository_id: manifest.repository_id.clone(),
        manifest_digest: manifest.manifest_digest.clone(),
        decision: TaskAuthorizationBatchDecision::ConfirmReview,
        reviewer_actor: "human:synthetic-owner".into(),
        authority_source: "conversation:synthetic-owner".into(),
        recorded_at: chrono::Utc::now().to_rfc3339(),
        reason: "approve exact fresh synthetic children".into(),
    };
    record_task_authorization_batch_review(&primary, &manifest, &review, &runtime).unwrap();
    trace.returned(Stage::Review, Outcome::Ok);
    let rule = |id, restriction, outcome| {
        let capacity_only = capacity.strip_prefix(EMPTY).unwrap();
        format!(
            r#"schema_version = 2
{capacity_only}
[[rules]]
id = "{id}"
effect = "publish"
target = "repository-revision"
destination = "configured-branch"
restriction = "{restriction}"
[[cases]]
rule = "{id}"
scenario = "exact_selector"
expect = "{outcome}"
[[cases]]
rule = "{id}"
scenario = "wrong_effect"
expect = "unavailable"
[[cases]]
rule = "{id}"
scenario = "missing_authority"
expect = "unavailable"
"#
        )
    };
    let rule_a = rule("child-a-rule", "deny", "denied");
    let rule_b = rule("child-b-rule", "require_review", "review_required");
    stage(&child_a, "WI-A", &runtime, Some(&a), &rule_a);
    stage(&child_b, "WI-B", &runtime, Some(&b), &rule_b);
    let rendezvous_budget = Duration::from_secs(120);
    let (ready_tx, ready_rx) = mpsc::channel();
    let (go_a, wait_a) = mpsc::channel();
    let (go_b, wait_b) = mpsc::channel();
    let launch = |root: std::path::PathBuf,
                  wi: &'static str,
                  caller: TaskAuthorizationCaller,
                  wait: mpsc::Receiver<()>| {
        let ready = Arc::new(ready_tx.clone());
        PRE_PARENT_CLAIM_TEST_HOOK.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                ready.send(wi).unwrap();
                wait.recv_timeout(rendezvous_budget + Duration::from_secs(5))
                    .expect("race cancelled before both WI attempts reached pre-claim");
            }));
        });
        let stage = if wi == "WI-A" {
            Stage::WorkerA
        } else {
            Stage::WorkerB
        };
        trace.classified(
            stage,
            || submit(&root, wi, &runtime, Some(&caller)),
            submission_outcome,
        )
    };
    let (first, second) = thread::scope(|scope| {
        let one = scope.spawn(move || launch(child_a, "WI-A", a, wait_a));
        let two = scope.spawn(move || launch(child_b, "WI-B", b, wait_b));
        let permitted = trace.classified(
            Stage::Rendezvous,
            || rendezvous::permit(&ready_rx, [go_a, go_b], rendezvous_budget),
            |permitted| {
                if *permitted {
                    Outcome::Ok
                } else {
                    Outcome::Err
                }
            },
        );
        let (a, b) = (one.join(), two.join());
        assert!(
            permitted,
            "both distinct child WIs did not reach pre-claim in one bounded window"
        );
        (a.unwrap(), b.unwrap())
    });
    trace.enter(Stage::FirstReadback);
    let child_a_won = matches!(first, QualifiedLocalRuleSubmission::Published(_));
    let (winner, loser) = if child_a_won {
        (first, second)
    } else {
        (second, first)
    };
    let QualifiedLocalRuleSubmission::Published(revision) = winner else {
        panic!("no managed send: {winner:?}")
    };
    assert_eq!(
        loser,
        QualifiedLocalRuleSubmission::Refused(QualifiedLocalRuleRefusal::BudgetExhausted)
    );
    assert_eq!(git(&receiver, &["rev-parse", "HEAD"]), revision);
    assert_eq!(
        git(
            &receiver,
            &["rev-list", "--count", &format!("{armed_tip}..HEAD")]
        ),
        "1"
    );
    assert_eq!(
        git(&receiver, &["show", &format!("HEAD:{RULE}")]),
        if child_a_won {
            rule_a.trim_end()
        } else {
            rule_b.trim_end()
        }
    );
    let journal = GitRepository::discover(&primary)
        .unwrap()
        .topology()
        .unwrap()
        .common_dir
        .join("cockpit-rule-submissions-v2");
    assert_eq!(
        fs::read_dir(&journal)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("parent-"))
            .count(),
        1
    );
    let original_repository = repository_id(&primary);
    let stable_files = |prefix: &str| {
        fs::read_dir(&journal)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(prefix))
            .map(|entry| (entry.file_name(), fs::read(entry.path()).unwrap()))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let previous_roster = stable_files("roster-");
    let previous_debit = stable_files("parent-");
    assert_eq!(previous_roster.len(), 1);
    assert_eq!(previous_debit.len(), 1);
    trace.returned(Stage::FirstReadback, Outcome::Ok);
    trace.enter(Stage::SecondReadback);
    let alternate = root.join("alternate.git");
    let source_receiver = sibling_git_operand(&primary, &receiver);
    clone_bare_receiver(&primary, &source_receiver, &alternate);
    git(
        &alternate,
        &["update-ref", "refs/heads/adjusted", &revision],
    );
    add_canonical_receiver_remote(&primary, "adjusted-alias", &alternate);
    fetch_fixture_receiver(&primary, "adjusted-alias", &alternate, "adjusted");
    attach_with_development_base(
        &primary,
        &DevelopmentBaseSelection {
            remote: "adjusted-alias".into(),
            branch: "adjusted".into(),
        },
    )
    .unwrap();
    assert_eq!(repository_id(&primary), original_repository);

    let c = caller("WI-C");
    let d = caller("WI-D");
    let child_c = root.join("child-c");
    let child_d = root.join("child-d");
    for (checkout, name, wi, actor) in [
        (&child_c, "child-c", "WI-C", &c),
        (&child_d, "child-d", "WI-D", &d),
    ] {
        add_tree(&primary, checkout, name, &revision);
        owner(checkout, wi, &runtime, Some(actor));
        let checked = checkout.join(format!(".ai/work-items/active/{wi}.contract.json"));
        let contract: Value = serde_json::from_slice(&fs::read(checked).unwrap()).unwrap();
        let topology = GitRepository::discover(checkout)
            .unwrap()
            .topology()
            .unwrap();
        store
            .register(WorktreeRegistration {
                schema_version: 1,
                repository_id: repository_id(checkout),
                work_item_id: wi.into(),
                contract_digest: cockpit_protocol::digest_json(&contract).unwrap(),
                worktree_path: topology.worktree_path.to_str().unwrap().into(),
                branch: topology.branch.unwrap(),
                head: topology.head.unwrap(),
                generation: 1,
                declaration: CollaborationDeclaration::default(),
                runtime: binding.clone(),
                environment: None,
            })
            .unwrap();
    }
    let request = TaskAuthorizationBatchRequest {
        schema_version: 1,
        repository_id: original_repository.to_string(),
        members: ["WI-C", "WI-D"]
            .map(|wi| TaskAuthorizationBatchMemberRequest {
                work_item_id: wi.into(),
                actions: vec![PUBLISH_CONFIGURED_PROJECT_RULES_ACTION.into()],
                expires_at: "2098-01-01T00:00:00Z".into(),
                budget: TaskAuthorizationBatchBudget {
                    start_quota: 1,
                    retry_budget_by_check: Default::default(),
                },
            })
            .to_vec(),
    };
    let alternate_manifest =
        prepare_task_authorization_batch_manifest(&primary, &request, &runtime).unwrap();
    let alternate_review = TaskAuthorizationBatchReview {
        manifest_digest: alternate_manifest.manifest_digest.clone(),
        ..review
    };
    assert!(
        record_task_authorization_batch_review(
            &primary,
            &alternate_manifest,
            &alternate_review,
            &runtime
        )
        .is_err()
    );
    stage(
        &child_c,
        "WI-C",
        &runtime,
        Some(&c),
        &rule("child-c-rule", "deny", "denied"),
    );
    assert_eq!(
        submit(&child_c, "WI-C", &runtime, Some(&c)),
        QualifiedLocalRuleSubmission::Refused(QualifiedLocalRuleRefusal::BudgetOriginUnverified)
    );
    assert_eq!(
        git(&alternate, &["rev-parse", "refs/heads/adjusted"]),
        revision
    );
    assert_eq!(git(&receiver, &["rev-parse", "HEAD"]), revision);
    assert_eq!(stable_files("roster-"), previous_roster);
    assert_eq!(stable_files("parent-"), previous_debit);
    trace.returned(Stage::SecondReadback, Outcome::Ok);
}
