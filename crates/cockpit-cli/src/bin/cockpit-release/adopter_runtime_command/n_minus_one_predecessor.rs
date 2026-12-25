use std::{
    ffi::OsString,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    NMinusOneCommands, append_step, host_executable_name, n_minus_one_verification,
    require_n_minus_one_root,
};
use crate::adopter_scaffold::{PrepareNMinusOneFixtureInputs, prepare_n_minus_one_fixture};

pub(super) const WORK_ITEM: &str = "n-minus-one-lifecycle";
pub(super) const BRANCH: &str = "release-adopter-n-minus-one";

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
    pub(crate) to_digest: String,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Progress {
    pub(super) repository_id: String,
    pub(super) schema: String,
    pub(super) work_item: String,
    pub(super) branch: String,
    pub(super) pull_request: String,
    pub(super) base_revision: String,
    pub(super) archived_contract_digest: String,
    pub(super) head: String,
    pub(super) failure_reason: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct FinalizeContext<'a> {
    pub(super) branch: &'a str,
    pub(super) worktree: &'a Path,
    pub(super) base_branch: &'a str,
    pub(super) base_remote: &'a str,
    pub(super) provider: &'a str,
    pub(super) pull_request: &'a str,
}

pub(super) struct StageFailure {
    pub(super) status: ExitCode,
    pub(super) reason: String,
}

impl From<anyhow::Error> for StageFailure {
    fn from(error: anyhow::Error) -> Self {
        eprintln!("adopter upgrade acceptance failed: {error:#}");
        Self {
            status: ExitCode::FAILURE,
            reason: error.to_string(),
        }
    }
}

pub(super) fn check(status: ExitCode, reason: String) -> Result<(), StageFailure> {
    if status != ExitCode::SUCCESS {
        return Err(StageFailure { status, reason });
    }
    Ok(())
}

pub(crate) fn run(inputs: Inputs) -> Result<ExitCode> {
    require_n_minus_one_root(&inputs.run_root, "predecessor stage")?;
    let mut progress = Progress::default();
    let status = match execute(&inputs, &mut progress) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            progress.failure_reason = failure.reason;
            failure.status
        }
    };
    persist_progress(&inputs.run_root, &progress)?;
    Ok(status)
}

fn persist_progress(root: &Path, progress: &Progress) -> Result<()> {
    let mut handoff = tempfile::NamedTempFile::new_in(root)?;
    serde_json::to_writer(handoff.as_file_mut(), progress)?;
    handoff.write_all(b"\n")?;
    handoff.persist(root.join("predecessor-stage.json"))?;
    Ok(())
}

fn execute(inputs: &Inputs, progress: &mut Progress) -> Result<(), StageFailure> {
    let root = &inputs.run_root;
    validate_paths(root, &inputs.output, &inputs.from_digest, &inputs.to_digest)?;
    let commands = NMinusOneCommands {
        root,
        output: &inputs.output,
        rustup_home: &inputs.rustup_home,
        rustup_toolchain: &inputs.rustup_toolchain,
        path: &inputs.path,
    };
    let repository = root.join("adopter");
    let repo = repository.as_os_str();
    let steps = root.join("steps.jsonl");
    check(
        prepare_n_minus_one_fixture(PrepareNMinusOneFixtureInputs {
            run_root: root.clone(),
            rustup_home: inputs.rustup_home.clone(),
            rustup_toolchain: inputs.rustup_toolchain.clone(),
            path: inputs.path.clone(),
            isolation_bin: root.join("to").join(host_executable_name()),
        })?,
        String::new(),
    )?;
    for (name, command, options) in [
        ("from-attach.json", &["attach"][..], &[][..]),
        (
            "from-profile.json",
            &["profile", "confirm"],
            &[
                "--program",
                "cargo",
                "--args",
                "test,--locked,--package,adopter",
            ],
        ),
        (
            "from-agent-install.json",
            &["agent", "install"],
            &["--provider", "auto"],
        ),
        ("from-agent-doctor.json", &["agent", "doctor"], &["--json"]),
    ] {
        let mut arguments = command
            .iter()
            .copied()
            .map(OsString::from)
            .collect::<Vec<_>>();
        arguments.extend([OsString::from("--repo"), repo.to_os_string()]);
        arguments.extend(options.iter().copied().map(OsString::from));
        check(commands.run(name, arguments)?, format!("{name} failed"))?;
    }
    let doctor = read_json(&inputs.output.join("from-agent-doctor.json"))?;
    progress.repository_id = predecessor_identity(&doctor)?.to_owned();
    persist_progress(root, progress)?;

    fs::create_dir_all(repository.join(".ai/evidence"))
        .context("prepare old protocol directories")?;
    append_step(&steps, "old-protocol-directories", "passed", None, false)?;
    progress.schema = repository_schema(&repository.join(".ai/cockpit.toml"))?;
    commit(&repository, "attach adopter governance state")?;
    append_step(
        &steps,
        "old-schema-assertion",
        "passed",
        Some(&format!(
            "old Runtime repository schema {}",
            progress.schema
        )),
        false,
    )?;
    git(&repository, &["switch", "-q", "-c", BRANCH])?;
    progress.work_item = WORK_ITEM.into();
    progress.branch = BRANCH.into();
    progress.pull_request = format!("acceptance://{}/{WORK_ITEM}", inputs.from_tag);
    let mut start = vec![
        OsString::from("start"),
        "--repo".into(),
        repo.to_os_string(),
    ];
    if semver::Version::parse(&inputs.from_version)
        .context("invalid predecessor version")?
        .major
        >= 2
    {
        start.extend(["--deliverable".into(), "repository_work".into()]);
    }
    start.extend(
        [
            "--id",
            WORK_ITEM,
            "--intent",
            "Validate upgrade without losing governed history.",
            "--goal",
            "Prove N-1 compatibility and explicit migration.",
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
            "--verification",
            "cargo test --locked --package adopter",
        ]
        .into_iter()
        .map(OsString::from),
    );
    check(
        commands.run("old-start.json", start)?,
        "old-start.json failed".into(),
    )?;

    let contract = repository.join(format!(".ai/work-items/active/{WORK_ITEM}.contract.json"));
    progress.base_revision = contract_base(&contract)?;
    let name = format!("{WORK_ITEM}.finalize-context.json");
    let context = root.join(&name);
    crate::adopter_install_acceptance::write_json(
        &context,
        &FinalizeContext {
            branch: BRANCH,
            worktree: &repository,
            base_branch: BRANCH,
            base_remote: "local",
            provider: "release-adopter-upgrade-harness",
            pull_request: &progress.pull_request,
        },
    )?;
    fs::copy(&context, inputs.output.join("work-items").join(name))
        .context("copy predecessor finalization context")?;
    let plan = "old-finalize-plan.json";
    check(
        commands.run(
            plan,
            vec![
                "work-item".into(),
                "finalize-plan".into(),
                "--repo".into(),
                repo.to_os_string(),
                "--id".into(),
                WORK_ITEM.into(),
                "--input".into(),
                context.into_os_string(),
            ],
        )?,
        format!("{plan} failed"),
    )?;
    validate_finalize_plan(&read_json(&inputs.output.join(plan))?)?;

    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(repository.join("src/lib.rs"))
        .and_then(|mut file| file.write_all(b"\n// N-1 acceptance mutation\n"))
        .context("write predecessor fixture change")?;
    git(&repository, &["add", "src/lib.rs"])?;
    git(
        &repository,
        &["commit", "-qm", "adopter change before upgrade"],
    )?;
    let mut verification_failure = String::new();
    let status = n_minus_one_verification::verify_and_archive(
        n_minus_one_verification::Inputs {
            run_root: root.clone(),
            output: inputs.output.clone(),
            work_item: WORK_ITEM.into(),
            rustup_home: inputs.rustup_home.clone(),
            rustup_toolchain: inputs.rustup_toolchain.clone(),
            path: inputs.path.clone(),
            from_version: inputs.from_version.clone(),
            from_digest: inputs.from_digest.clone(),
            finish_and_archive: true,
            repository_id: Some(progress.repository_id.clone()),
        },
        |reason| verification_failure = reason.into(),
    )
    .map_err(|error| {
        eprintln!("cockpit-release: {error}");
        StageFailure {
            status: ExitCode::FAILURE,
            reason: "old verification stage failed".into(),
        }
    })?;
    check(status, verification_failure)?;

    let archived = repository.join(format!(".ai/work-items/archive/{WORK_ITEM}.contract.json"));
    progress.archived_contract_digest = format!(
        "sha256:{}",
        cockpit_release::manifest::sha256_file(&archived)
            .context("read predecessor archived Contract digest")?
    );
    commit(&repository, "commit N-1 adopter lifecycle archive")?;
    let head = crate::adopter_platform::output(
        Command::new("git")
            .arg("-C")
            .arg(&repository)
            .args(["rev-parse", "HEAD"])
            .stderr(Stdio::inherit()),
    )
    .context("read predecessor archive Git HEAD")?;
    check(
        ExitCode::from(crate::isolation_fallback::status_code(head.status)),
        String::new(),
    )?;
    progress.head = String::from_utf8(head.stdout)
        .context("decode predecessor archive Git HEAD")?
        .trim_end_matches(['\r', '\n'])
        .to_owned();
    Ok(())
}

pub(super) fn validate_paths(root: &Path, output: &Path, from: &str, to: &str) -> Result<()> {
    let root = crate::adopter_platform::canonical_command_path(root)?;
    let output = crate::adopter_platform::canonical_command_path(output)?;
    ensure!(
        !output.starts_with(&root) && fs::symlink_metadata(&output)?.is_dir(),
        "predecessor acceptance output must be outside the isolated run root"
    );
    ensure!(
        fs::symlink_metadata(output.join("work-items"))?.is_dir(),
        "predecessor acceptance work-item evidence directory must be a regular directory"
    );
    for (label, digest) in [("from", from), ("to", to)] {
        let directory = root.join(label);
        ensure!(
            fs::symlink_metadata(&directory)?.is_dir(),
            "invalid N-1 Runtime directory: {label}"
        );
        let runtime = directory.join(host_executable_name());
        ensure!(
            fs::symlink_metadata(&runtime)?.is_file(),
            "invalid pinned N-1 Runtime: {label}"
        );
        ensure!(
            format!(
                "sha256:{}",
                cockpit_release::manifest::sha256_file(&runtime)?
            ) == digest,
            "pinned N-1 Runtime bytes do not match the selected digest: {label}"
        );
    }
    Ok(())
}

pub(super) fn read_json(path: &Path) -> Result<Value> {
    serde_json::from_slice(&fs::read(path)?).with_context(|| format!("parse {}", path.display()))
}

pub(super) fn doctor_has_no_problems(doctor: &Value) -> bool {
    let no_problems = match &doctor["problems"] {
        Value::Null => true,
        Value::Array(values) => values.is_empty(),
        Value::Object(values) => values.is_empty(),
        Value::String(value) => value.is_empty(),
        Value::Number(value) => value.as_f64() == Some(0.0),
        Value::Bool(_) => false,
    };
    doctor["state"] == "VERIFIED" && no_problems
}

fn predecessor_identity(doctor: &Value) -> Result<&str> {
    ensure!(
        doctor_has_no_problems(doctor),
        "old Agent doctor did not verify"
    );
    doctor["repositoryId"]
        .as_str()
        .filter(|value| !value.is_empty())
        .context("old Agent doctor did not report a repository identity")
}

fn repository_schema(path: &Path) -> Result<String> {
    let content = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok("1".into()),
        Err(error) => return Err(error).context("read old Runtime repository schema"),
    };
    let schema = content
        .lines()
        .find_map(|line| {
            let rest = line.strip_prefix("repository_schema_version")?;
            let value = rest
                .trim_start_matches(|ch: char| ch.is_ascii_whitespace())
                .strip_prefix('=')?;
            Some(
                value
                    .split('=')
                    .next()?
                    .chars()
                    .filter(|ch| !ch.is_ascii_whitespace())
                    .collect::<String>(),
            )
        })
        .unwrap_or_else(|| "1".into());
    ensure!(
        !schema.is_empty() && schema.bytes().all(|b| b.is_ascii_digit()),
        "old Runtime wrote an invalid repository schema"
    );
    Ok(schema)
}

pub(super) fn contract_base(contract: &Path) -> Result<String> {
    ensure!(
        fs::symlink_metadata(contract).is_ok_and(|metadata| metadata.is_file()),
        "old Work Item Contract was not created as a regular file"
    );
    let document = read_json(contract)?;
    document["baseRevision"]
        .as_str()
        .filter(|rev| cockpit_core::lower_hex::has_width(rev, &[40]))
        .map(str::to_owned)
        .context("old Contract base revision is missing or malformed")
}

fn validate_finalize_plan(plan: &Value) -> Result<()> {
    ensure!(
        plan["state"] == "planned" && plan["workItemId"] == WORK_ITEM,
        "old finalize-plan did not bind the Work Item"
    );
    Ok(())
}

pub(super) fn git(repository: &Path, arguments: &[&str]) -> Result<(), StageFailure> {
    crate::adopter_install_acceptance::checkpoint()?;
    let status = crate::adopter_platform::status(
        Command::new("git")
            .arg("-C")
            .arg(repository)
            .args(arguments),
    )
    .context("run isolated predecessor Git command")?;
    check(
        ExitCode::from(crate::isolation_fallback::status_code(status)),
        String::new(),
    )
}

pub(super) fn commit(repository: &Path, message: &str) -> Result<(), StageFailure> {
    git(repository, &["add", "."])?;
    git(repository, &["commit", "-qm", message])
}
