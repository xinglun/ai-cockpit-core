use std::{
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::{Value, json};

use super::{
    NMinusOneCommands, UpgradeRuntime, append_step, install, n_minus_one_history,
    n_minus_one_predecessor::{
        BRANCH, FinalizeContext, Progress, StageFailure, WORK_ITEM, check, commit, contract_base,
        doctor_has_no_problems, git, read_json, validate_paths,
    },
    require_n_minus_one_root,
};
use crate::{
    adopter_cleanup, adopter_install_acceptance::write_json, adopter_migration_receipt,
    adopter_same_schema_compatibility, adopter_source_integrity,
    staged_attempt_validation::prefixed_digest,
};

const NEXT_ITEM: &str = "n-minus-one-post-migration";
const NEXT_BRANCH: &str = "release-adopter-post-migration";
const PROVIDER: &str = "release-adopter-upgrade-harness";
const AUTHORITY: &str = "release-adopter-upgrade-acceptance";

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    pub(crate) run_root: PathBuf,
    #[arg(long)]
    pub(crate) output: PathBuf,
    #[arg(long)]
    pub(crate) rustup_home: PathBuf,
    #[arg(long)]
    pub(crate) rustup_toolchain: String,
    #[arg(long)]
    pub(crate) path: OsString,
    #[arg(long)]
    pub(crate) from_tag: String,
    #[arg(long)]
    pub(crate) from_version: String,
    #[arg(long)]
    pub(crate) from_digest: String,
    #[arg(long)]
    pub(crate) to_tag: String,
    #[arg(long)]
    pub(crate) to_version: String,
    #[arg(long)]
    pub(crate) to_digest: String,
    #[arg(long)]
    pub(crate) source_repository: PathBuf,
    #[arg(long, allow_hyphen_values = true)]
    pub(crate) source_before_status: String,
    #[arg(long)]
    pub(crate) source_repository_id: String,
    #[arg(long)]
    pub(crate) source_ai_digest: String,
}

struct ArchivedLifecycle<'a> {
    runtime: UpgradeRuntime,
    worktree: &'a Path,
    work_item: &'a str,
    branch: &'a str,
    pull_request: &'a str,
    base_revision: &'a str,
    head: &'a str,
    contract_digest: &'a str,
}

type StageResult<T> = Result<T, StageFailure>;

pub(crate) fn run(inputs: Inputs) -> Result<ExitCode> {
    require_n_minus_one_root(&inputs.run_root, "upgrade lifecycle")?;
    let stage = Upgrade {
        commands: NMinusOneCommands {
            root: &inputs.run_root,
            output: &inputs.output,
            rustup_home: &inputs.rustup_home,
            rustup_toolchain: &inputs.rustup_toolchain,
            path: &inputs.path,
        },
        inputs: &inputs,
    };
    match stage.execute() {
        Ok(()) => Ok(ExitCode::SUCCESS),
        Err(failure) => {
            write_progress(
                &inputs.run_root,
                "upgrade-result.json",
                &json!({
                    "failureReason": failure.reason,
                }),
            )?;
            Ok(failure.status)
        }
    }
}

struct Upgrade<'a> {
    commands: NMinusOneCommands<'a>,
    inputs: &'a Inputs,
}

impl Upgrade<'_> {
    fn execute(&self) -> StageResult<()> {
        let inputs = self.inputs;
        let root = &inputs.run_root;
        validate_paths(root, &inputs.output, &inputs.from_digest, &inputs.to_digest)?;
        let handoff = root.join("predecessor-stage.json");
        ensure_stage(
            fs::symlink_metadata(&handoff).is_ok_and(|metadata| metadata.is_file()),
            "predecessor stage did not produce its handoff",
        )?;
        let prior: Progress =
            serde_json::from_slice(&fs::read(handoff).context("read predecessor stage handoff")?)
                .context("parse predecessor stage handoff")?;
        let adopter = root.join("adopter");
        let doctor = read_json(&inputs.output.join("from-agent-doctor.json"))?;
        ensure_stage(
            prior.failure_reason.is_empty()
                && prefixed_digest(&prior.repository_id)
                && doctor["repositoryId"] == prior.repository_id.as_str()
                && doctor_has_no_problems(&doctor)
                && prior.work_item == WORK_ITEM
                && prior.branch == BRANCH
                && prior.pull_request == format!("acceptance://{}/{WORK_ITEM}", inputs.from_tag)
                && is_revision(&prior.base_revision),
            "predecessor stage handoff is missing or inconsistent",
        )?;
        let old_control = self.close_archive(
            &prior.repository_id,
            ArchivedLifecycle {
                runtime: UpgradeRuntime::Predecessor,
                worktree: &adopter,
                work_item: WORK_ITEM,
                branch: BRANCH,
                pull_request: &prior.pull_request,
                base_revision: &prior.base_revision,
                head: &prior.head,
                contract_digest: &prior.archived_contract_digest,
            },
        )?;
        self.mark("old-lifecycle-closed")?;
        self.history(n_minus_one_history::Operation::Capture)?;
        self.migrate(&old_control, &prior.schema)?;
        self.history(n_minus_one_history::Operation::Verify)?;
        commit(&old_control, "record approved adopter migration")?;
        let control = self.successor(&old_control, &prior.repository_id)?;
        self.mark("continued-operation")?;
        self.verify_isolation(&control)?;
        self.mark("isolation")
    }

    fn migrate(&self, repository: &Path, old_schema: &str) -> StageResult<()> {
        let runtime = UpgradeRuntime::Successor;
        let compatibility_path = self.runtime(
            runtime,
            "new-compatibility.json",
            &["compatibility"],
            repository,
            &[] as &[&str],
        )?;
        let compatibility = read_json(&compatibility_path)?;
        let required = &compatibility["requiredRepositorySchemaVersion"];
        let required_schema = match required {
            Value::String(value) => value.clone(),
            value => value.to_string(),
        };
        let migration_state = self.inputs.output.join("migration-state.json");
        match (old_schema, required_schema.as_str()) {
            ("1", "2") => {
                ensure_stage(
                    compatibility["state"] == "MIGRATION_REQUIRED"
                        && compatibility["repositorySchemaVersion"] == 1,
                    "new Runtime did not require migration",
                )?;
                let plan = self.runtime(
                    runtime,
                    "migration-plan.json",
                    &["migrate", "plan"],
                    repository,
                    &[] as &[&str],
                )?;
                validate_migration_plan(&read_json(&plan)?)?;
                self.verify_migration_refusal(repository)?;
                let receipt = self.runtime(
                    runtime,
                    "migration-apply-approved.json",
                    &["migrate", "apply"],
                    repository,
                    &["--approved"],
                )?;
                let status =
                    adopter_migration_receipt::validate(adopter_migration_receipt::Inputs {
                        receipt,
                        runtime_version: self.inputs.to_version.clone(),
                        runtime_digest: self.inputs.to_digest.clone(),
                    });
                ensure_stage(
                    status == ExitCode::SUCCESS,
                    "migration receipt lacks new Runtime identity or chain metadata",
                )?;
                write_json(
                    &migration_state,
                    &json!({
                        "schemaVersion": 1, "state": "migrated", "fromSchema": 1, "toSchema": 2,
                    }),
                )?;
            }
            ("2", "2") => {
                let status = adopter_same_schema_compatibility::record(
                    adopter_same_schema_compatibility::Inputs {
                        compatibility: compatibility_path,
                        output: migration_state,
                    },
                )
                .map_err(|error| anyhow::anyhow!("{error}"))?;
                check(status, String::new())?;
            }
            _ => {
                return Err(anyhow::anyhow!(
                    "unsupported N-1 schema transition: {old_schema} -> {required_schema}"
                )
                .into());
            }
        }
        Ok(())
    }

    fn verify_migration_refusal(&self, repository: &Path) -> StageResult<()> {
        let inputs = self.inputs;
        let root = &inputs.run_root;
        let name = "migration-apply-without-approval";
        let stderr_path = root.join(format!("{name}.stderr"));
        let stdout = fs::File::create(inputs.output.join(format!("{name}.json")))
            .context("create unapproved migration stdout")?;
        let stderr =
            fs::File::create(&stderr_path).context("create unapproved migration stderr")?;
        let mut command = Command::new(UpgradeRuntime::Successor.binary(root));
        command
            .args(["migrate", "apply", "--repo"])
            .arg(repository)
            .env_clear()
            .env("HOME", root.join("home"))
            .env("XDG_CONFIG_HOME", root.join("xdg"))
            .env("TMPDIR", root.join("tmp"))
            .env("CARGO_HOME", root.join("cargo"))
            .env("CARGO_TARGET_DIR", root.join("cargo/target"))
            .env("RUSTUP_HOME", &inputs.rustup_home)
            .env("RUSTUP_TOOLCHAIN", &inputs.rustup_toolchain)
            .env("PATH", &inputs.path)
            .env("LANG", "C")
            .env("LC_ALL", "C")
            .stdout(stdout)
            .stderr(stderr);
        #[cfg(windows)]
        crate::adopter_platform::isolate_platform(
            &mut command,
            &root.join("home"),
            &root.join("xdg"),
            &root.join("tmp"),
        );
        let status = crate::adopter_platform::status(&mut command)
            .context("check unapproved migration refusal")?;
        ensure_stage(
            !status.success(),
            "migration-apply-without-approval.json unexpectedly succeeded",
        )?;
        let persisted = inputs.output.join(format!("{name}.stderr"));
        fs::copy(&stderr_path, &persisted).context("persist unapproved migration stderr")?;
        append_step(
            &root.join("steps.jsonl"),
            &format!("{name}.json"),
            "passed",
            Some("expected-fail"),
            false,
        )?;
        let message = fs::read(&persisted)
            .context("unapproved migration did not explain approval")?
            .to_ascii_lowercase();
        ensure_stage(
            [
                b"approved".as_slice(),
                b"approval".as_slice(),
                b"human".as_slice(),
            ]
            .into_iter()
            .any(|word| message.windows(word.len()).any(|part| part == word)),
            "unapproved migration did not explain approval",
        )
    }

    fn successor(&self, repository: &Path, repository_id: &str) -> StageResult<PathBuf> {
        let inputs = self.inputs;
        let runtime = UpgradeRuntime::Successor;
        let compatibility = self.runtime(
            runtime,
            "new-compatibility-after.json",
            &["compatibility"],
            repository,
            &[] as &[&str],
        )?;
        let compatibility = read_json(&compatibility)?;
        ensure_stage(
            compatibility["state"] == "COMPATIBLE" && compatibility["repositorySchemaVersion"] == 2,
            "migrated adopter is not compatible",
        )?;
        git(repository, &["branch", "-f", BRANCH, "HEAD"])?;
        git(
            repository,
            &[
                "update-ref",
                "refs/remotes/origin/release-adopter-n-minus-one",
                "HEAD",
            ],
        )?;
        git(repository, &["switch", "-q", "-c", NEXT_BRANCH, BRANCH])?;
        self.runtime(
            runtime,
            "new-start.json",
            &["start"],
            repository,
            &[
                "--id",
                NEXT_ITEM,
                "--intent",
                "Validate operation after an approved repository migration.",
                "--goal",
                "Prove the new Runtime can govern a fresh Work Item after N-1 migration.",
                "--scope",
                "src/**",
                "--scope",
                ".ai/**",
                "--scope",
                "Cargo.lock",
                "--out-of-scope",
                "target",
                "--risk",
                "normal",
                "--authority",
                "authorized",
                "--acceptance",
                "cargo test passes",
                "--required-evidence",
                "verification",
            ],
        )?;
        let contract = repository.join(format!(".ai/work-items/active/{NEXT_ITEM}.contract.json"));
        let base_revision = contract_base(&contract).map_err(|error| {
            anyhow::anyhow!("{}", error.to_string().replacen("old ", "new ", 1))
        })?;
        let pull_request = format!("acceptance://{}/{NEXT_ITEM}", inputs.to_tag);
        let context_name = format!("{NEXT_ITEM}.finalize-context.json");
        let context = inputs.run_root.join(&context_name);
        write_json(
            &context,
            &FinalizeContext {
                branch: NEXT_BRANCH,
                worktree: repository,
                base_branch: NEXT_BRANCH,
                base_remote: "local",
                provider: PROVIDER,
                pull_request: &pull_request,
            },
        )?;
        fs::copy(
            &context,
            inputs.output.join("work-items").join(context_name),
        )
        .context("copy successor finalization context")?;
        let plan = self.runtime(
            runtime,
            "new-finalize-plan.json",
            &["work-item", "finalize-plan"],
            repository,
            &[
                OsStr::new("--id"),
                OsStr::new(NEXT_ITEM),
                OsStr::new("--input"),
                context.as_os_str(),
            ],
        )?;
        let plan = read_json(&plan)?;
        ensure_stage(
            plan["state"] == "planned" && plan["workItemId"] == NEXT_ITEM,
            "new finalize-plan did not bind the Work Item",
        )?;
        self.runtime(
            runtime,
            "new-preflight.json",
            &["preflight"],
            repository,
            &[OsStr::new("--contract"), contract.as_os_str()],
        )?;
        self.runtime(
            runtime,
            "new-checkpoint.json",
            &["checkpoint"],
            repository,
            &["--id", NEXT_ITEM],
        )?;
        let doctor = self.runtime(
            runtime,
            "new-agent-doctor.json",
            &["agent", "doctor"],
            repository,
            &["--json"],
        )?;
        ensure_stage(
            doctor_has_no_problems(&read_json(&doctor)?),
            "new Agent doctor did not verify",
        )?;
        let verified = self.runtime(
            runtime,
            "new-verify.json",
            &["verify"],
            repository,
            &["--work-item", NEXT_ITEM, "--workers", "1"],
        )?;
        ensure_stage(
            self.verification_matches(&read_json(&verified)?),
            "new verification output lacks new Runtime identity",
        )?;
        let evidence = repository.join(format!(".ai/evidence/{NEXT_ITEM}.verification.json"));
        ensure_stage(
            evidence.is_file(),
            "new Runtime did not record verification evidence",
        )?;
        ensure_stage(
            self.verification_matches(&read_json(&evidence)?),
            "new verification evidence lacks Runtime identity",
        )?;
        self.runtime(
            runtime,
            "new-finish.json",
            &["finish"],
            repository,
            &["--id", NEXT_ITEM],
        )?;
        self.runtime(
            runtime,
            "new-archive.json",
            &["archive"],
            repository,
            &["--id", NEXT_ITEM],
        )?;
        let contract_digest = archived_digest(repository, NEXT_ITEM)?;
        commit(
            repository,
            "commit post-migration adopter lifecycle archive",
        )?;
        let head = git_text(repository, &["rev-parse", "HEAD"])?;
        self.close_archive(
            repository_id,
            ArchivedLifecycle {
                runtime,
                worktree: repository,
                work_item: NEXT_ITEM,
                branch: NEXT_BRANCH,
                pull_request: &pull_request,
                base_revision: &base_revision,
                head: &head,
                contract_digest: &contract_digest,
            },
        )
    }

    fn close_archive(
        &self,
        repository_id: &str,
        archive: ArchivedLifecycle<'_>,
    ) -> StageResult<PathBuf> {
        let inputs = self.inputs;
        let worktree = archive.worktree;
        let root = &inputs.run_root;
        let (
            tag,
            version,
            digest,
            prefix,
            source,
            control_name,
            control_branch,
            reason,
            close_reason,
        ) = match archive.runtime {
            UpgradeRuntime::Predecessor => (
                &inputs.from_tag,
                &inputs.from_version,
                &inputs.from_digest,
                "old",
                "adopter",
                "old-control",
                "release-adopter-old-control",
                "The isolated N-1 lifecycle branch and worktree were removed before close.",
                "Confirm the N-1 Runtime lifecycle and preserved history after public Release evidence passed.",
            ),
            UpgradeRuntime::Successor => (
                &inputs.to_tag,
                &inputs.to_version,
                &inputs.to_digest,
                "new",
                "old-control",
                "new-control",
                "release-adopter-new-control",
                "The post-migration lifecycle branch and worktree were removed before close.",
                "Confirm continued governed operation after approved migration and public Release evidence passed.",
            ),
        };
        ensure_stage(
            worktree == root.join(source)
                && fs::symlink_metadata(worktree).is_ok_and(|metadata| metadata.is_dir())
                && fs::symlink_metadata(worktree.join(".git"))
                    .is_ok_and(|metadata| metadata.is_dir())
                && worktree
                    .canonicalize()
                    .context("resolve archived upgrade worktree")?
                    .parent()
                    == Some(
                        root.canonicalize()
                            .context("resolve upgrade run root")?
                            .as_path(),
                    ),
            "upgrade worktree is outside the acceptance temp boundary",
        )?;
        let directory_identity = adopter_cleanup::directory_identity(worktree)?;
        ensure_stage(
            is_revision(archive.head)
                && git_text(worktree, &["rev-parse", "HEAD"])? == archive.head
                && git_text(worktree, &["branch", "--show-current"])? == archive.branch
                && archived_digest(worktree, archive.work_item)? == archive.contract_digest,
            "archived upgrade worktree does not match its handoff",
        )?;
        let control = root.join(control_name);
        ensure_stage(
            matches!(fs::symlink_metadata(&control), Err(error) if error.kind() == std::io::ErrorKind::NotFound),
            "upgrade control checkout already exists",
        )?;
        crate::adopter_install_acceptance::checkpoint()?;
        let mut clone = Command::new("git");
        clone.args(["clone", "-q"]).arg(worktree).arg(&control);
        git_status(&mut clone)?;
        git(
            &control,
            &[
                "config",
                "--local",
                "user.name",
                "AI Cockpit N-1 Acceptance",
            ],
        )?;
        git(
            &control,
            &[
                "config",
                "--local",
                "user.email",
                "ai-cockpit-n-minus-one@example.invalid",
            ],
        )?;
        git(&control, &["switch", "-q", "-c", control_branch])?;
        crate::adopter_install_acceptance::checkpoint()?;
        adopter_cleanup::remove_upgrade_worktree(root, worktree, &directory_identity)
            .with_context(|| {
                format!("{prefix} lifecycle worktree removal failed after bounded retries")
            })?;
        git(&control, &["worktree", "prune"])?;
        let mut delete = Command::new("git");
        delete
            .arg("-C")
            .arg(&control)
            .args(["branch", "-D", archive.branch])
            .stdout(Stdio::null());
        git_status(&mut delete)?;
        ensure_stage(
            matches!(fs::symlink_metadata(worktree), Err(error) if error.kind() == std::io::ErrorKind::NotFound),
            &format!("{prefix} lifecycle worktree was not removed before close"),
        )?;

        let item = archive.work_item;
        let branch = archive.branch;
        let head = archive.head;
        let pull_request = archive.pull_request;
        let receipt_name = format!("{item}.finalize-receipt.json");
        let receipt_path = root.join(&receipt_name);
        let receipt = json!({
            "schemaVersion": 1,
            "receiptId": format!("release-adopter-upgrade-{item}"),
            "operationId": format!("delete-{item}"),
            "repositoryId": repository_id, "workItemId": item,
            "runtimeVersion": version, "runtimeDigest": digest, "provider": PROVIDER,
            "pullRequest": {"number":1,"url":pull_request,"headRevision":head,"baseBranch":branch,
                "baseRemote":"local","baseRevision":archive.base_revision,"mergeCommit":head},
            "branch":{"name":branch,"remote":"local","headRevision":head},
            "worktree":{"worktreeId":item,"path":worktree,"branch":branch,"headRevision":head},
            "before":{"pullRequest":"merged","branch":"present","worktree":"clean"},
            "after":{"pullRequest":"merged","branch":"deleted","worktree":"removed"},
            "result":{"disposition":"deleted","failureCodes":[],"unknownCodes":[]},
            "actor":"harness:release-adopter-upgrade","authoritySource":AUTHORITY,
            "reason":reason,"timestamp":timestamp(),"contractDigest":archive.contract_digest,
            "resourceContext":{"branch":branch,"worktree":worktree,"baseBranch":branch,
                "baseRemote":"local","provider":PROVIDER,"pullRequest":pull_request}
        });
        write_json(&receipt_path, &receipt)?;
        fs::copy(
            &receipt_path,
            inputs.output.join("work-items").join(receipt_name),
        )
        .context("copy upgrade finalization receipt")?;
        let recorded = self.runtime(
            archive.runtime,
            &format!("{prefix}-finalize.json"),
            &["work-item", "finalize"],
            &control,
            &[
                OsStr::new("--id"),
                OsStr::new(item),
                OsStr::new("--input"),
                receipt_path.as_os_str(),
            ],
        )?;
        let recorded = read_json(&recorded)?;
        ensure_stage(
            recorded["state"] == "recorded" && recorded["disposition"] == "deleted",
            &format!("{prefix} finalize receipt was not recorded as deleted"),
        )?;
        let verified = self.runtime(
            archive.runtime,
            &format!("{prefix}-finalize-verify.json"),
            &["work-item", "finalize-verify"],
            &control,
            &["--id", item],
        )?;
        let verified = read_json(&verified)?;
        ensure_stage(
            verified["state"] == "verified" && verified["disposition"] == "deleted",
            &format!("{prefix} finalize verification did not pass"),
        )?;
        self.runtime(
            archive.runtime,
            &format!("{prefix}-close.json"),
            &["close"],
            &control,
            &[
                "--id",
                item,
                "--human-decision",
                "approved",
                "--actor",
                "human:release-acceptance",
                "--authority-source",
                AUTHORITY,
                "--reason",
                close_reason,
                "--evidence-ref",
                &format!(".ai/evidence/{item}.verification.json"),
                "--policy-ref",
                &format!("{AUTHORITY}:{tag}"),
                "--decided-at",
                &timestamp(),
                "--resume-condition",
                "none",
            ],
        )?;
        let binding =
            install::record_close_decision(&inputs.output, &control, repository_id, item)?;
        write_progress(root, "upgrade-close-binding.json", &binding)?;
        Ok(control)
    }

    fn verify_isolation(&self, control: &Path) -> StageResult<()> {
        let inputs = self.inputs;
        let root = &inputs.run_root;
        let scanner = UpgradeRuntime::Successor.binary(root);
        let status = adopter_source_integrity::run(adopter_source_integrity::Inputs {
            source_repository: inputs.source_repository.clone(),
            source_before_status: inputs.source_before_status.clone(),
            source_before_manifest: root.join("source-before.manifest"),
            source_output: inputs.output.clone(),
            source_repository_id: inputs.source_repository_id.clone(),
            source_ai_digest: inputs.source_ai_digest.clone(),
            source_scanner: scanner.clone(),
            run_root: root.clone(),
            home_root: root.join("home"),
            xdg_root: root.join("xdg"),
            tmp_root: root.join("tmp"),
            cargo_root: root.join("cargo"),
            manifest_scanner: scanner.clone(),
            containment_scanner: scanner,
            adopter_repository: control
                .to_str()
                .context("upgrade checkout path is not UTF-8")?
                .into(),
            repository_identity: inputs.output.join("from-agent-doctor.json"),
            output: inputs.output.clone(),
        })
        .map_err(|error| anyhow::anyhow!("{error}"))?;
        check(status, String::new())
    }

    fn runtime<S: AsRef<OsStr>>(
        &self,
        runtime: UpgradeRuntime,
        name: &str,
        commands: &[&str],
        repository: &Path,
        options: &[S],
    ) -> StageResult<PathBuf> {
        let mut arguments = commands
            .iter()
            .copied()
            .map(OsString::from)
            .collect::<Vec<_>>();
        arguments.extend([
            OsString::from("--repo"),
            repository.as_os_str().to_os_string(),
        ]);
        arguments.extend(options.iter().map(|option| option.as_ref().to_os_string()));
        check(
            self.commands.run_with(runtime, name, arguments)?,
            format!("{name} failed"),
        )?;
        Ok(self.inputs.output.join(name))
    }

    fn history(&self, operation: n_minus_one_history::Operation) -> StageResult<()> {
        let mut reason = String::new();
        let status = n_minus_one_history::run_with_reason(
            n_minus_one_history::Inputs {
                operation,
                run_root: self.inputs.run_root.clone(),
                output: self.inputs.output.clone(),
            },
            |diagnostic| reason = diagnostic.into(),
        )?;
        check(status, reason)
    }

    fn mark(&self, name: &str) -> StageResult<()> {
        append_step(
            &self.inputs.run_root.join("steps.jsonl"),
            name,
            "passed",
            None,
            false,
        )?;
        Ok(())
    }

    fn verification_matches(&self, proof: &Value) -> bool {
        proof["runtimeVersion"] == self.inputs.to_version.as_str()
            && proof["runtimeDigest"] == self.inputs.to_digest.as_str()
            && proof["passed"] == true
    }
}

fn validate_migration_plan(plan: &Value) -> StageResult<()> {
    let has_steps = match &plan["steps"] {
        Value::Array(values) => !values.is_empty(),
        Value::Object(values) => !values.is_empty(),
        Value::String(value) => !value.is_empty(),
        Value::Number(value) => value.as_f64().is_some_and(|n| n.abs() >= 1.0),
        _ => false,
    };
    ensure_stage(
        plan["state"] == "MIGRATION_REQUIRED"
            && plan["humanApprovalRequired"] == true
            && plan["currentSchema"] == 1
            && has_steps,
        "migration plan was not approval-gated or adjacent",
    )
}

fn ensure_stage(condition: bool, message: &str) -> StageResult<()> {
    if !condition {
        return Err(anyhow::anyhow!("{message}").into());
    }
    Ok(())
}

fn archived_digest(repository: &Path, item: &str) -> Result<String> {
    let contract = repository.join(format!(".ai/work-items/archive/{item}.contract.json"));
    ensure!(
        fs::symlink_metadata(&contract).is_ok_and(|metadata| metadata.is_file()),
        "archived upgrade Contract is missing or symlinked"
    );
    Ok(format!(
        "sha256:{}",
        cockpit_release::manifest::sha256_file(&contract)?
    ))
}

fn is_revision(revision: &str) -> bool {
    revision.len() == 40
        && revision
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn git_status(command: &mut Command) -> StageResult<()> {
    let status =
        crate::adopter_platform::status(command).context("run isolated upgrade Git command")?;
    check(
        ExitCode::from(crate::isolation_fallback::status_code(status)),
        String::new(),
    )
}

fn git_text(repository: &Path, arguments: &[&str]) -> StageResult<String> {
    let output = crate::adopter_platform::output(
        Command::new("git")
            .arg("-C")
            .arg(repository)
            .args(arguments)
            .stderr(Stdio::inherit()),
    )
    .context("read isolated upgrade Git state")?;
    check(
        ExitCode::from(crate::isolation_fallback::status_code(output.status)),
        String::new(),
    )?;
    let content = String::from_utf8(output.stdout).context("decode isolated upgrade Git state")?;
    Ok(content.trim_end_matches(['\r', '\n']).into())
}

fn timestamp() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn write_progress(root: &Path, name: &str, progress: &Value) -> Result<()> {
    let file = tempfile::NamedTempFile::new_in(root)?;
    serde_json::to_writer(file.as_file(), progress)?;
    file.persist(root.join(name))?;
    Ok(())
}
