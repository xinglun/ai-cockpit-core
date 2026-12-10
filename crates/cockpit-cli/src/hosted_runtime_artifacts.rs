use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

pub(crate) const COMMAND: &str = "__hosted-runtime-artifacts";
const MAX_ARTIFACT_BYTES: u64 = 64 * 1024 * 1024;

fn digest(bytes: &[u8]) -> String {
    format!("sha256:{}", hex::encode(Sha256::digest(bytes)))
}

fn is_digest(value: &Value) -> bool {
    value.as_str().is_some_and(|value| {
        value.len() == 71
            && value.starts_with("sha256:")
            && value[7..]
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    })
}

fn regular_file_bytes(path: &Path) -> Result<Vec<u8>> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let parent = path.parent().context("artifact path has no parent")?;
        let name = path.file_name().context("artifact path has no filename")?;
        let relative = Path::new(std::ffi::OsStr::from_bytes(name.as_bytes()));
        cockpit_verification::gate_plan::read_hosted_evidence(parent, relative)
            .with_context(|| format!("read regular artifact {}", path.display()))
    }
    #[cfg(not(unix))]
    {
        let metadata = fs::symlink_metadata(path)
            .with_context(|| format!("inspect artifact {}", path.display()))?;
        if !metadata.file_type().is_file() || metadata.len() > MAX_ARTIFACT_BYTES {
            bail!(
                "artifact must be a bounded regular file: {}",
                path.display()
            );
        }
        fs::read(path).with_context(|| format!("read regular artifact {}", path.display()))
    }
}

fn parse_object(bytes: &[u8], label: &str) -> Result<Value> {
    let value: Value =
        serde_json::from_slice(bytes).with_context(|| format!("parse {label} JSON"))?;
    if !value.is_object() {
        bail!("{label} must be a JSON object");
    }
    Ok(value)
}

fn json_file(path: &Path, label: &str) -> Result<(Vec<u8>, Value)> {
    let bytes = regular_file_bytes(path)?;
    let value = parse_object(&bytes, label)?;
    Ok((bytes, value))
}

fn verify_receipt_bindings(
    work_item_id: &str,
    runtime_digest: &str,
    formal: &Value,
    verified: &Value,
    source_status: &Value,
) -> Result<()> {
    if !work_item_id
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        || work_item_id.is_empty()
    {
        bail!("unsafe Work Item ID");
    }
    if !runtime_digest.starts_with("sha256:")
        || runtime_digest.len() != 71
        || !runtime_digest[7..]
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        bail!("candidate Runtime digest is invalid");
    }
    if verified["workItemId"] != work_item_id || source_status["workItemId"] != work_item_id {
        bail!("Work Item identity differs between source and verified status");
    }
    if verified["verification"] != "verified" || verified["evidenceFreshness"]["state"] != "fresh" {
        bail!("isolated Runtime status does not report fresh verification");
    }
    let verified_digests = &verified["sourceDigests"];
    let source_digests = &source_status["sourceDigests"];
    let repository_id = &verified["repositoryId"];
    let contract_digest = &verified_digests["contract"];
    let snapshot_digest = &verified_digests["repositorySnapshot"];
    if !is_digest(repository_id) || !is_digest(contract_digest) || !is_digest(snapshot_digest) {
        bail!(
            "verified Runtime status contains an invalid repository, Contract, or snapshot digest"
        );
    }
    if source_status["repositoryId"] != *repository_id {
        bail!("source and isolated Runtime repository identities differ");
    }
    if source_digests["contract"] != *contract_digest
        || source_digests["repositorySnapshot"] != *snapshot_digest
    {
        bail!("source and isolated Runtime Contract or snapshot bindings differ");
    }

    let receipt = &formal["receipt"];
    if !receipt.is_object() {
        bail!("formal verification receipt is missing its nested receipt");
    }
    if formal["workItemId"] != work_item_id || formal["passed"] != true {
        bail!("formal verification receipt has the wrong Work Item identity or is not passed");
    }
    if formal["runtimeDigest"] != runtime_digest || receipt["runtimeDigest"] != runtime_digest {
        bail!("formal verification receipt Runtime identity differs from the executed Runtime");
    }
    if !formal["runtimeVersion"]
        .as_str()
        .is_some_and(|value| !value.trim().is_empty())
    {
        bail!("formal verification receipt has no Runtime version");
    }
    if receipt["runtimeVersion"] != formal["runtimeVersion"]
        || receipt["workItemId"] != work_item_id
        || receipt["passed"] != true
    {
        bail!("nested verification receipt identity is inconsistent");
    }
    if formal["repositoryId"] != *repository_id || receipt["repositoryId"] != *repository_id {
        bail!("formal verification receipt repository identity differs from Runtime status");
    }
    if formal["contractDigest"] != *contract_digest {
        bail!("formal verification receipt Contract digest differs from Runtime status");
    }
    if formal["repositorySnapshotDigest"] != *snapshot_digest {
        bail!("formal verification receipt snapshot digest differs from Runtime status");
    }
    let plan = &receipt["planReceipt"];
    if !plan.is_object()
        || plan["workItemId"] != work_item_id
        || plan["repositoryId"] != *repository_id
    {
        bail!("formal verification plan receipt identity is inconsistent");
    }
    if plan["repositorySnapshotDigest"] != *snapshot_digest {
        bail!("formal verification plan receipt snapshot differs from Runtime status");
    }
    Ok(())
}

#[cfg(unix)]
fn install_workspace_receipt(root: &Path, work_item_id: &str, bytes: &[u8]) -> Result<()> {
    use rustix::fs::{AtFlags, FileType, Mode, OFlags, openat, renameat, statat, unlinkat};
    use std::{
        fs::File,
        io::{Read, Write},
        sync::atomic::{AtomicU64, Ordering},
    };
    static TEMPORARY_SEQUENCE: AtomicU64 = AtomicU64::new(0);

    fn open_directory(parent: &File, name: &str) -> Result<File> {
        let descriptor = openat(
            parent,
            name,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::NOFOLLOW,
            Mode::empty(),
        )
        .with_context(|| format!("open workspace evidence directory {name}"))?;
        let file = File::from(descriptor);
        if !file.metadata()?.is_dir() {
            bail!("workspace evidence path component is not a directory");
        }
        Ok(file)
    }

    let root_descriptor = openat(
        rustix::fs::CWD,
        root,
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::NOFOLLOW,
        Mode::empty(),
    )
    .context("open workspace root without following links")?;
    let root_file = File::from(root_descriptor);
    let ai = open_directory(&root_file, ".ai")?;
    let evidence = open_directory(&ai, "evidence")?;
    let filename = format!("{work_item_id}.verification.json");

    match statat(&evidence, filename.as_str(), AtFlags::SYMLINK_NOFOLLOW) {
        Ok(metadata) if FileType::from_raw_mode(metadata.st_mode) != FileType::RegularFile => {
            bail!("canonical workspace receipt target is not a regular non-symlink file");
        }
        Ok(_) => {}
        Err(error) if error == rustix::io::Errno::NOENT => {}
        Err(error) => return Err(error).context("inspect canonical workspace receipt target"),
    }

    let mut temporary_name = None;
    let mut temporary_file = None;
    for _ in 0..128 {
        let sequence = TEMPORARY_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let name = format!(".{work_item_id}.{}.{}.tmp", std::process::id(), sequence);
        match openat(
            &evidence,
            name.as_str(),
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW,
            Mode::from_raw_mode(0o600),
        ) {
            Ok(descriptor) => {
                temporary_file = Some(File::from(descriptor));
                temporary_name = Some(name);
                break;
            }
            Err(error) if error == rustix::io::Errno::EXIST => {}
            Err(error) => return Err(error).context("create temporary workspace receipt"),
        }
    }
    let temporary_name =
        temporary_name.context("unable to allocate temporary workspace receipt")?;
    let mut temporary_file =
        temporary_file.expect("temporary name and file are installed together");
    let write_result = (|| -> Result<()> {
        temporary_file
            .write_all(bytes)
            .context("write temporary workspace receipt")?;
        temporary_file
            .flush()
            .context("flush temporary workspace receipt")?;
        temporary_file
            .sync_all()
            .context("sync temporary workspace receipt")?;
        Ok(())
    })();
    drop(temporary_file);
    if let Err(failure) = write_result {
        let _ = unlinkat(&evidence, temporary_name.as_str(), AtFlags::empty());
        return Err(failure);
    }

    if let Err(failure) = renameat(
        &evidence,
        temporary_name.as_str(),
        &evidence,
        filename.as_str(),
    ) {
        let _ = unlinkat(&evidence, temporary_name.as_str(), AtFlags::empty());
        return Err(failure).context("atomically install workspace receipt");
    }
    rustix::fs::fsync(&evidence).context("sync workspace evidence directory")?;

    let installed_descriptor = openat(
        &evidence,
        filename.as_str(),
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .context("reopen installed workspace receipt")?;
    let installed_file = File::from(installed_descriptor);
    if !installed_file.metadata()?.is_file() {
        bail!("installed workspace receipt is not a regular file");
    }
    let mut installed = Vec::new();
    installed_file
        .take(MAX_ARTIFACT_BYTES + 1)
        .read_to_end(&mut installed)
        .context("read installed workspace receipt")?;
    if installed.len() as u64 > MAX_ARTIFACT_BYTES || installed != bytes {
        bail!("atomic workspace receipt bytes differ from the verified source");
    }
    Ok(())
}
#[cfg(not(unix))]
fn install_workspace_receipt(root: &Path, work_item_id: &str, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let ai = root.join(".ai");
    let evidence = ai.join("evidence");
    for directory in [root, ai.as_path(), evidence.as_path()] {
        let metadata = fs::symlink_metadata(directory)?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            bail!("workspace evidence directory must be a real directory");
        }
    }
    let target = evidence.join(format!("{work_item_id}.verification.json"));
    if let Ok(metadata) = fs::symlink_metadata(&target)
        && (metadata.file_type().is_symlink() || !metadata.is_file())
    {
        bail!("canonical workspace receipt target is not a regular non-symlink file");
    }
    let mut temporary = tempfile::Builder::new()
        .prefix(".hosted-runtime-receipt.")
        .tempfile_in(&evidence)?;
    temporary.write_all(bytes)?;
    temporary.as_file().sync_all()?;
    temporary
        .persist(&target)
        .map_err(|failure| failure.error)?;
    if regular_file_bytes(&target)? != bytes {
        bail!("atomic workspace receipt bytes differ from the verified source");
    }
    Ok(())
}

fn sync(arguments: &[OsString]) -> Result<()> {
    if arguments.len() != 10 {
        bail!(
            "usage: {COMMAND} sync <runtime> <workspace> <execution-root> <formal-receipt> <verified-status> <source-status> <work-item-id> <runtime-digest> <workspace-status> <workspace-status-stderr>"
        );
    }
    let runtime = PathBuf::from(&arguments[0]);
    let workspace = PathBuf::from(&arguments[1]);
    let execution_root = PathBuf::from(&arguments[2]);
    let formal_path = PathBuf::from(&arguments[3]);
    let verified_path = PathBuf::from(&arguments[4]);
    let source_status_path = PathBuf::from(&arguments[5]);
    let work_item_id = arguments[6]
        .to_str()
        .context("Work Item ID must be UTF-8")?;
    let runtime_digest = arguments[7]
        .to_str()
        .context("Runtime digest must be UTF-8")?;
    let workspace_status_path = PathBuf::from(&arguments[8]);
    let workspace_status_stderr = PathBuf::from(&arguments[9]);

    for (root, label) in [
        (&workspace, "workspace root"),
        (&execution_root, "isolated execution root"),
    ] {
        let metadata = fs::symlink_metadata(root).with_context(|| format!("inspect {label}"))?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            bail!("{label} must be a real directory");
        }
    }
    let expected = execution_root
        .join(".ai")
        .join("evidence")
        .join(format!("{work_item_id}.verification.json"));
    if formal_path != expected {
        bail!("formal receipt path does not match the exact Work Item target");
    }
    let (formal_bytes, formal) = json_file(&formal_path, "formal verification receipt")?;
    let (_, verified) = json_file(&verified_path, "verified Runtime status")?;
    let (_, source_status) = json_file(&source_status_path, "source Runtime status")?;
    verify_receipt_bindings(
        work_item_id,
        runtime_digest,
        &formal,
        &verified,
        &source_status,
    )?;
    install_workspace_receipt(&workspace, work_item_id, &formal_bytes)?;

    let status_code = crate::hosted_runtime_command::run_status(
        &runtime,
        &workspace,
        work_item_id,
        &workspace_status_path,
        &workspace_status_stderr,
    );
    if status_code != 0 {
        bail!("candidate Runtime could not recheck the synchronized workspace receipt");
    }
    let (_, workspace_status) = json_file(&workspace_status_path, "workspace Runtime status")?;
    if workspace_status["workItemId"] != work_item_id
        || workspace_status["repositoryId"] != formal["repositoryId"]
        || workspace_status["sourceDigests"]["contract"] != formal["contractDigest"]
        || workspace_status["sourceDigests"]["repositorySnapshot"]
            != formal["repositorySnapshotDigest"]
        || workspace_status["verification"] != "verified"
        || workspace_status["evidenceFreshness"]["state"] != "fresh"
    {
        bail!("candidate Runtime did not accept the synchronized workspace receipt as fresh");
    }
    if regular_file_bytes(
        &workspace
            .join(".ai/evidence")
            .join(format!("{work_item_id}.verification.json")),
    )? != formal_bytes
    {
        bail!("canonical workspace receipt bytes differ from the verified receipt");
    }
    Ok(())
}

fn archive(source: &Path, destination: &Path) -> Result<()> {
    let bytes = regular_file_bytes(source)?;
    crate::repository_gate_report::write_report_bytes_atomically(destination, &bytes)
        .context("archive hosted formal receipt")?;
    if regular_file_bytes(destination)? != bytes {
        bail!("archived formal receipt bytes differ from source");
    }
    Ok(())
}

fn python_ensure_ascii(value: &str) -> String {
    let mut output = String::from("\"");
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\u{0008}' => output.push_str("\\b"),
            '\u{000c}' => output.push_str("\\f"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            character if (character as u32) < 0x20 => {
                output.push_str(&format!("\\u{:04x}", character as u32));
            }
            character if character.is_ascii() => output.push(character),
            character => {
                let mut units = [0u16; 2];
                for unit in character.encode_utf16(&mut units).iter() {
                    output.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }
    output.push('"');
    output
}

fn environment_digest() -> String {
    const IGNORED: &[&str] = &[
        "_",
        "SHLVL",
        "OLDPWD",
        "GITHUB_ACTION",
        "GITHUB_ENV",
        "GITHUB_OUTPUT",
        "GITHUB_PATH",
        "GITHUB_STATE",
        "GITHUB_STEP_SUMMARY",
        "AI_COCKPIT_DEFER_WORKTREE_CLEANUP",
        "ROUTE_CONTRACT_PATH",
        "ROUTE_LANE",
        "ROUTE_PROFILE",
        "AI_COCKPIT_VERIFICATION_RECEIPT",
        "AI_COCKPIT_VERIFICATION_ORCHESTRATION",
        "AI_COCKPIT_RUNTIME_BIN",
        "AI_COCKPIT_VERIFICATION_REPOSITORY",
        "AI_COCKPIT_GATE_ID",
        "AI_COCKPIT_GATE_MANIFEST_DIGEST",
        "AI_COCKPIT_GATE_ROUTE_RECEIPT_DIGEST",
        "AI_COCKPIT_GATE_STAGE",
    ];
    let mut pairs = std::env::vars()
        .filter(|(key, _)| !IGNORED.contains(&key.as_str()))
        .collect::<Vec<_>>();
    pairs.sort();
    let encoded = format!(
        "[{}]",
        pairs
            .iter()
            .map(|(key, value)| format!(
                "[{},{}]",
                python_ensure_ascii(key),
                python_ensure_ascii(value)
            ))
            .collect::<Vec<_>>()
            .join(",")
    );
    digest(encoded.as_bytes())
}

fn seal(arguments: &[OsString]) -> Result<String> {
    if arguments.len() != 4 {
        bail!(
            "usage: {COMMAND} seal <runtime-stdout> <formal-receipt> <source-head> <cargo-context-json>"
        );
    }
    let stdout_path = PathBuf::from(&arguments[0]);
    let formal_path = PathBuf::from(&arguments[1]);
    let source_head = arguments[2].to_str().context("source head must be UTF-8")?;
    let cargo_context: Value = serde_json::from_slice(
        arguments[3]
            .to_str()
            .context("Cargo context must be UTF-8")?
            .as_bytes(),
    )
    .context("parse Cargo reuse context")?;
    let stdout_bytes = regular_file_bytes(&stdout_path)?;
    let formal_bytes = regular_file_bytes(&formal_path)?;
    crate::reject_duplicate_json_keys(&stdout_bytes).map_err(anyhow::Error::msg)?;
    crate::reject_duplicate_json_keys(&formal_bytes).map_err(anyhow::Error::msg)?;
    let output: Value =
        serde_json::from_slice(&stdout_bytes).context("parse hosted Runtime stdout JSON")?;
    let formal: Value =
        serde_json::from_slice(&formal_bytes).context("parse formal receipt JSON")?;
    let receipt = formal
        .get("receipt")
        .filter(|value| value.is_object())
        .context("formal receipt has no nested receipt")?;
    if !output.is_object()
        || output.get("workItemId").unwrap_or(&formal["workItemId"]) != &formal["workItemId"]
    {
        bail!("Runtime stdout has an invalid Work Item identity");
    }
    let output_receipt = output
        .get("planReceipt")
        .and_then(Value::as_object)
        .context("Runtime stdout has no plan receipt")?;
    let mut projection = serde_json::Map::new();
    for (key, _) in receipt
        .as_object()
        .expect("receipt was checked as an object")
    {
        projection.insert(key.clone(), output.get(key).cloned().unwrap_or(Value::Null));
    }
    projection.insert(
        "workItemId".to_string(),
        output_receipt
            .get("workItemId")
            .cloned()
            .unwrap_or(Value::Null),
    );
    if Value::Object(projection) != *receipt
        || !output.get("plannedNodes").is_some_and(Value::is_array)
    {
        bail!("Runtime stdout does not project to the formal receipt");
    }

    let names = [
        ("repository", "GITHUB_REPOSITORY"),
        ("runId", "GITHUB_RUN_ID"),
        ("runAttempt", "GITHUB_RUN_ATTEMPT"),
        ("job", "GITHUB_JOB"),
        ("headSha", "GITHUB_SHA"),
        ("runnerOs", "RUNNER_OS"),
    ];
    let mut provider = serde_json::Map::new();
    let mut provider_complete = std::env::var("GITHUB_ACTIONS").is_ok_and(|value| value == "true");
    for (field, variable) in names {
        let value = std::env::var(variable).unwrap_or_default();
        provider_complete &= !value.is_empty();
        provider.insert(field.to_string(), Value::String(value));
    }
    let provider_context = if provider_complete && provider["headSha"] == source_head {
        Some(Value::Object(provider))
    } else {
        None
    };
    Ok(serde_json::to_string(&json!({
        "schemaVersion": 1,
        "source": "runtime_stdout",
        "file": "hosted-runtime-execution.json",
        "sha256": digest(&stdout_bytes),
        "providerContext": provider_context,
        "environmentDigest": environment_digest(),
        "cargoContext": cargo_context,
    }))?)
}

fn report(arguments: &[OsString]) -> Result<()> {
    if arguments.len() != 11 {
        bail!(
            "usage: {COMMAND} report <report-path> <formal-receipt> <work-item-id> <runtime-digest> <execution-repository> <preflight-state> <verification-state> <failure-reason> <initial-actions-json> <refreshed-actions-json> <execution-output-json>"
        );
    }
    let report_path = PathBuf::from(&arguments[0]);
    let formal_path = PathBuf::from(&arguments[1]);
    let value = |index: usize, label: &str| -> Result<&str> {
        arguments[index]
            .to_str()
            .with_context(|| format!("{label} must be UTF-8"))
    };
    let initial_actions: Value = serde_json::from_str(value(8, "initial actions")?)?;
    let refreshed_actions: Value = serde_json::from_str(value(9, "refreshed actions")?)?;
    let execution_output: Value = serde_json::from_str(value(10, "execution output")?)?;
    let formal_digest = match regular_file_bytes(&formal_path) {
        Ok(bytes) if !bytes.is_empty() => Value::String(digest(&bytes)),
        Ok(_) => Value::Null,
        Err(failure)
            if failure
                .downcast_ref::<std::io::Error>()
                .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound) =>
        {
            Value::Null
        }
        Err(failure) => {
            return Err(failure).context("read formal receipt for orchestration report");
        }
    };
    let failure_reason = value(7, "failure reason")?;
    let report = json!({
        "schemaVersion": 1,
        "workItemId": value(2, "Work Item ID")?,
        "runtimeDigest": value(3, "Runtime digest")?,
        "executionRepository": value(4, "execution repository")?,
        "formalReceiptDigest": formal_digest,
        "initialActions": initial_actions,
        "refreshedActions": refreshed_actions,
        "preflightState": value(5, "preflight state")?,
        "verificationState": value(6, "verification state")?,
        "failureReason": if failure_reason.is_empty() { Value::Null } else { Value::String(failure_reason.to_string()) },
        "executionOutput": execution_output,
    });
    let mut bytes =
        serde_json::to_vec_pretty(&report).context("encode hosted Runtime orchestration report")?;
    bytes.push(b'\n');
    crate::repository_gate_report::write_report_bytes_atomically(&report_path, &bytes)
        .context("write hosted Runtime orchestration report")
}

pub(crate) fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    let arguments = arguments.collect::<Vec<_>>();
    let Some(operation) = arguments.first().and_then(|value| value.to_str()) else {
        eprintln!("usage: {COMMAND} <sync|archive|seal|report> ...");
        return 2;
    };
    let result = match operation {
        "sync" => sync(&arguments[1..]),
        "archive" if arguments.len() == 3 => {
            archive(&PathBuf::from(&arguments[1]), &PathBuf::from(&arguments[2]))
        }
        "archive" => Err(anyhow::anyhow!(
            "usage: {COMMAND} archive <source-evidence> <destination>"
        )),
        "seal" => seal(&arguments[1..]).map(|value| println!("{value}")),
        "report" => report(&arguments[1..]),
        _ => Err(anyhow::anyhow!(
            "usage: {COMMAND} <sync|archive|seal|report> ..."
        )),
    };
    match result {
        Ok(()) => 0,
        Err(failure) => {
            eprintln!("hosted Runtime artifact operation failed: {failure:#}");
            1
        }
    }
}
