use cockpit_core::Digest;
use cockpit_protocol::{RuntimeContext, TaskAuthorizationCaller, TaskAuthorizationTarget};
use cockpit_repository::{
    DelegatedReopenAttempt, DelegatedReopenDestination, DelegatedReopenObservation,
    DelegatedReopenObservationPort, DelegatedReopenRun, DelegatedReopenRunState,
    DelegatedReopenTargetIntent,
};
use serde_json::{Value, json};
use std::{cell::Cell, fs, path::Path, process::Command};

pub const ID: &str = "WI-REOPEN";
pub fn runtime() -> RuntimeContext {
    RuntimeContext {
        runtime_version: "test-runtime".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"test-runtime"),
    }
}

pub fn git(path: &Path, args: &[&str]) -> String {
    fixture_git(Command::new("git"), path, args)
}

fn fixture_git(mut command: Command, path: &Path, args: &[&str]) -> String {
    let isolation = tempfile::tempdir().expect("private synthetic Git configuration");
    let global = isolation.path().join("gitconfig");
    fs::write(&global, b"").expect("empty synthetic Git configuration");
    let mut hooks = std::ffi::OsString::from("core.hooksPath=");
    hooks.push(isolation.path());

    command
        .env_remove("GIT_CONFIG")
        .env_remove("GIT_CONFIG_SYSTEM")
        .env_remove("GIT_CONFIG_COUNT")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .env_remove("GIT_TEMPLATE_DIR")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", global)
        .arg("-c")
        .arg(hooks)
        .args([
            "-c",
            "commit.gpgSign=false",
            "-c",
            "user.name=AI Cockpit Test",
            "-c",
            "user.email=ai-cockpit-test@example.invalid",
        ])
        .args(args)
        .current_dir(path);
    if args.first() == Some(&"init") {
        command.arg("--template=");
    }
    let output = command.output().expect("git");
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

#[test]
fn synthetic_git_ignores_host_signing_hooks_and_templates_in_its_own_commands() {
    let private = tempfile::tempdir().expect("isolated fixture parent");
    let config = private.path().join("inherited-gitconfig");
    let template = private.path().join("incoming-template");
    let hooks = private.path().join("inherited-hooks");
    let repository = private.path().join("repository");
    for directory in [&template, &hooks, &repository] {
        fs::create_dir(directory).unwrap();
    }
    fs::write(template.join("fixture-template-marker"), b"not ours").unwrap();
    let absent_signer = private.path().join("fixture-missing-signer");
    let set = |key: &str, value: &Path| {
        assert!(
            Command::new("git")
                .args(["config", "--file"])
                .arg(&config)
                .arg(key)
                .arg(value)
                .status()
                .unwrap()
                .success()
        );
    };
    set("gpg.program", &absent_signer);
    set("commit.gpgSign", Path::new("true"));
    set("init.templateDir", &template);
    set("core.hooksPath", &hooks);

    let inherited_git = || {
        let mut command = Command::new("git");
        command
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", &config)
            .env("GIT_TEMPLATE_DIR", &template)
            .env("GIT_CONFIG_COUNT", "2")
            .env("GIT_CONFIG_KEY_0", "commit.gpgSign")
            .env("GIT_CONFIG_VALUE_0", "true")
            .env("GIT_CONFIG_KEY_1", "core.hooksPath")
            .env("GIT_CONFIG_VALUE_1", &hooks);
        command
    };

    fixture_git(inherited_git(), &repository, &["init", "-q"]);
    assert!(!repository.join(".git/fixture-template-marker").exists());
    let chosen_hooks = fixture_git(
        inherited_git(),
        &repository,
        &["config", "--get", "core.hooksPath"],
    );
    assert_ne!(Path::new(&chosen_hooks), hooks);
    fixture_git(
        inherited_git(),
        &repository,
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "private unsigned fixture",
        ],
    );
    let committed = fixture_git(
        inherited_git(),
        &repository,
        &["cat-file", "commit", "HEAD"],
    );
    assert!(committed.contains("private unsigned fixture"));
    assert!(!committed.lines().any(|line| line.starts_with("gpgsig ")));
}

fn protected_archive() -> (tempfile::TempDir, TaskAuthorizationCaller, String) {
    let directory = tempfile::tempdir().expect("temporary repository");
    let root = directory.path();
    git(root, &["init", "-q"]);
    git(
        root,
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "archive fixture baseline",
        ],
    );
    cockpit_repository::attach(root).unwrap();
    let runtime = runtime();
    let caller = cockpit_protocol::TaskAuthorizationCaller {
        schema_version: 1,
        actor: "agent:fixture".into(),
        authority_source: "conversation:fixture".into(),
        assurance: cockpit_protocol::AssuranceLevel::SelfDeclared,
    };
    cockpit_repository::start_work_item_with_options(
        root,
        ID,
        "create a historical protected fixture",
        "retain an immutable owner-reviewed archive",
        &["src/**".into()],
        &cockpit_repository::WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec![
                "old work item verifies and closes under its own rules".into(),
            ],
            verification_commands: vec!["git diff --check".into()],
            task_authorization: Some(cockpit_protocol::TaskAuthorizationPolicy {
                schema_version: 1,
                agent_actor: caller.actor.clone(),
                authority_source: caller.authority_source.clone(),
                allowed_actions: [
                    "checkpoint",
                    "run_preflight",
                    "run_verification",
                    "finish",
                    "archive_when_reviewed",
                    "reopen_archived_work_item",
                ]
                .iter()
                .map(|action| (*action).into())
                .collect(),
                closeout_actions: Vec::new(),
                expires_at: None,
                public_target: None,
            }),
            ..Default::default()
        },
    )
    .unwrap();
    let active = root.join(".ai/work-items/active");
    let contract = active.join(format!("{ID}.contract.json"));
    cockpit_repository::preflight_work_item_with_runtime_report(root, &contract, &runtime).unwrap();
    let summary: Value =
        serde_json::from_slice(&fs::read(active.join(format!("{ID}.summary.json"))).unwrap())
            .unwrap();
    cockpit_repository::record_work_item_governance_controls_with_runtime(
        root, ID, &json!({"decisionEvidence":{
            "schemaVersion":1, "decisionId":"contract-preflight-review", "decision":"confirm_review",
            "workItemId":ID, "repositoryId":cockpit_repository::repository_id(root),
            "contractDigest":summary["preflightContractDigest"],
            "preflightDecisionDigest":summary["preflightDecisionDigest"],
            "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
            "recordedAt":summary["preflightAt"], "recordedBy":"human:fixture",
            "reason":"Initial owner decision for the synthetic old archive."
        }}), &runtime,
    ).unwrap();
    cockpit_repository::checkpoint_work_item_with_caller(root, ID, &runtime, Some(&caller))
        .unwrap();
    let run = crate::declared_verification_fixture::run_declared_request(
        root,
        &cockpit_repository::RepositoryVerificationRequest {
            node_id: "project-command-0".into(),
            program: "git".into(),
            args: vec!["diff".into(), "--check".into()],
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
            base_commit: crate::declared_verification_fixture::declared_base_revision(root, ID),
            workers: 1,
            work_item_id: Some(ID.into()),
            timeout_seconds: None,
            policy: cockpit_repository::RepositoryVerificationPolicy::ProfileAuthorized,
        },
        &runtime,
        Some(&caller),
        |_node, _pid, _started| Ok(()),
    )
    .unwrap();
    assert!(run.receipt.passed);
    cockpit_repository::record_verification_with_caller(
        root,
        ID,
        &serde_json::to_value(run.receipt).unwrap(),
        &runtime,
        &run.final_snapshot,
        Some(&caller),
    )
    .unwrap();
    cockpit_repository::finish_work_item_with_caller(root, ID, &runtime, Some(&caller)).unwrap();
    cockpit_repository::archive_work_item_with_caller(root, ID, &runtime, Some(&caller)).unwrap();
    let now = summary["preflightAt"]
        .as_str()
        .expect("preflight timestamp")
        .to_owned();
    (directory, caller, now)
}

pub struct ArchiveFixture {
    pub directory: tempfile::TempDir,
    pub caller: TaskAuthorizationCaller,
    pub target: Value,
    pub observer: SyntheticObserver,
    now: String,
}

pub struct SyntheticObserver {
    pub destination: DelegatedReopenDestination,
    pub identity_calls: Cell<usize>,
    pub observation_calls: Cell<usize>,
    finish: String,
}

impl SyntheticObserver {
    pub fn same_slug_other_project(&self) -> Self {
        let mut destination = self.destination.clone();
        destination.provider_repository_id = "other-project".into();
        Self {
            destination,
            identity_calls: Cell::new(0),
            observation_calls: Cell::new(0),
            finish: self.finish.clone(),
        }
    }
}

impl DelegatedReopenObservationPort for SyntheticObserver {
    fn configured_destination(&self) -> &DelegatedReopenDestination {
        &self.destination
    }

    fn identify_destination(
        &self,
    ) -> Result<DelegatedReopenDestination, cockpit_repository::DelegatedObservationUnavailable>
    {
        self.identity_calls.set(self.identity_calls.get() + 1);
        Ok(self.destination.clone())
    }

    fn observe(
        &self,
        subject: &DelegatedReopenTargetIntent,
    ) -> Result<DelegatedReopenObservation, cockpit_repository::DelegatedObservationUnavailable>
    {
        self.observation_calls.set(self.observation_calls.get() + 1);
        assert_eq!(subject.provider_origin, self.destination.provider_origin);
        assert_eq!(
            subject.provider_repository_id,
            self.destination.provider_repository_id
        );
        assert_eq!(subject.ci_selector, self.destination.ci_selector);
        Ok(DelegatedReopenObservation {
            destination: self.destination.clone(),
            archive_head: subject.archive_head.clone(),
            release_tag: subject.release_tag.clone(),
            base_commit: self.finish.clone(),
            same_project_default_tip: Some(self.finish.clone()),
            tag_commit: Some(self.finish.clone()),
            release_absent: true,
            complete_ci: true,
            authoritative_attempt: DelegatedReopenAttempt {
                run_id: "200".into(),
                sequence: 200,
                attempt: 2,
            },
            runs: vec![DelegatedReopenRun {
                provider_repository_id: self.destination.provider_repository_id.clone(),
                selector: self.destination.ci_selector.clone(),
                run_id: "200".into(),
                sequence: 200,
                attempt: 2,
                head: subject.archive_head.clone(),
                state: DelegatedReopenRunState::Failed,
            }],
        })
    }
}

fn next_day(timestamp: &str) -> String {
    let year = timestamp[..4].parse::<u32>().unwrap();
    let month = timestamp[5..7].parse::<usize>().unwrap();
    let day = timestamp[8..10].parse::<u32>().unwrap();
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let month_days = [
        31,
        28 + u32::from(leap),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let (year, month, day) = if day < month_days[month - 1] {
        (year, month, day + 1)
    } else if month < 12 {
        (year, month + 1, 1)
    } else {
        (year + 1, 1, 1)
    };
    format!("{year:04}-{month:02}-{day:02}{}", &timestamp[10..])
}

impl ArchiveFixture {
    pub fn new() -> Self {
        let (directory, caller, now) = protected_archive();
        let root = directory.path();
        let runtime = runtime();
        let finish = git(root, &["rev-parse", "HEAD"]);
        fs::write(
            root.join(".ai/policy.json"),
            serde_json::to_vec(&json!({
                "schemaVersion":1, "project":{"policyId":"strict-reopen", "layer":"project", "rules":[{
                    "operation":cockpit_protocol::REOPEN_ARCHIVED_WORK_ITEM_ACTION,
                    "approvalMode":"no_human_approval_for_low_risk",
                    "requiredEvidence":[cockpit_protocol::LOCAL_ARCHIVED_RECOVERY_EVIDENCE]
                }]}
            })).unwrap(),
        ).unwrap();
        let delegation = json!({
            "schemaVersion":1,"decisionId":"work-item-reopen-delegation",
            "repositoryId":cockpit_repository::repository_id(root),"workItemId":ID,
            "releaseTag":"v1.1.3","triggers":["hosted_ci_failure"],"maxReopens":1,
            "expiresAt":next_day(&now),"decidedAt":now,
            "actor":"human:fixture","authoritySource":"conversation:fixture",
            "reason":"allow exact synthetic target",
            "runtimeVersion":runtime.runtime_version,"runtimeDigest":runtime.runtime_digest
        });
        let recorded =
            cockpit_repository::record_reopen_delegation(root, ID, &delegation, &runtime).unwrap();
        git(root, &["add", "-f", "--", ".ai"]);
        git(root, &["commit", "-q", "-m", "archive with native review"]);
        let destination = DelegatedReopenDestination {
            target: TaskAuthorizationTarget {
                provider: "synthetic_gitlab".into(),
                repository: "group/subgroup/project".into(),
                base_branch: "stable/next".into(),
            },
            provider_origin: "https://synthetic.example.invalid".into(),
            provider_repository_id: "gitlab-project-42".into(),
            ci_selector: "project-required/pipeline".into(),
        };
        let target = json!({
            "schemaVersion":1,"kind":"delegated_reopen_target","workItemId":ID,
            "repositoryId":cockpit_repository::repository_id(root),
            "archiveHead":git(root, &["rev-parse", "HEAD"]),"delegatedActor":caller.actor,
            "target":destination.target,"providerOrigin":destination.provider_origin,
            "providerRepositoryId":destination.provider_repository_id,"ciSelector":destination.ci_selector,
            "releaseTag":"v1.1.3","delegationDigest":recorded["delegationDigest"],
        });
        let fixture = Self {
            directory,
            caller,
            target,
            observer: SyntheticObserver {
                destination,
                identity_calls: Cell::new(0),
                observation_calls: Cell::new(0),
                finish,
            },
            now,
        };
        let plan = fixture.controls(
            json!({"archivedRecoveryPlan":{"operation":"reopen","input":fixture.target}}),
        );
        fixture.approve(&plan);
        fixture
    }

    fn controls(&self, input: Value) -> Value {
        cockpit_repository::record_work_item_governance_controls_with_caller(
            self.directory.path(),
            ID,
            &input,
            &runtime(),
            Some(&self.caller),
        )
        .unwrap()
    }

    pub fn approval_input(&self, plan: &Value) -> Value {
        json!({
            "schemaVersion":1,"request":plan["request"],"bindingDigest":plan["bindingDigest"],
            "decision":"approve","recordedBy":"human:fixture","reason":"explicit exact local consent",
            "expiresAt":next_day(&self.now),
        })
    }

    pub fn approve(&self, plan: &Value) {
        self.controls(json!({"archivedRecoveryDecision":self.approval_input(plan)}));
    }
}
