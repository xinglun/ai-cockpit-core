use serde_json::{Value, json};
use std::{
    env,
    ffi::OsString,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[path = "hosted_worktree_removal_rule.rs"]
mod hosted_worktree_removal_rule;

use hosted_worktree_removal_rule::{
    TargetObservation, hosted_removal_route, recorded_snapshot_matches,
};

pub(crate) const SOURCE_PATH: &str = "crates/cockpit-cli/src/hosted_worktree_cleanup.rs";

fn error(message: &str) -> io::Error {
    io::Error::other(message)
}

fn git(repository: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(repository);
    command
}

fn git_bytes(repository: &Path, arguments: &[&str]) -> io::Result<Vec<u8>> {
    let output = git(repository)
        .args(arguments)
        .stderr(Stdio::inherit())
        .output()?;
    if !output.status.success() {
        return Err(error(&format!(
            "git {} failed: {}",
            arguments.join(" "),
            output.status
        )));
    }
    Ok(output.stdout)
}

fn git_common(repository: &Path) -> io::Result<PathBuf> {
    let bytes = git_bytes(repository, &["rev-parse", "--git-common-dir"])?;
    let path = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
    repository
        .join(path.trim_end_matches(['\r', '\n']))
        .canonicalize()
}

fn record_path(input: &Path) -> io::Result<PathBuf> {
    let directory = input
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()?;
    let filename = input
        .file_name()
        .ok_or_else(|| error("cleanup record has no filename"))?;
    Ok(directory.join(filename))
}

fn write_record(input: &Path, value: &Value) -> io::Result<PathBuf> {
    let record = record_path(input)?;
    match fs::symlink_metadata(&record) {
        Ok(metadata) if !metadata.is_file() => {
            return Err(error(&format!(
                "cleanup record must be a regular file: {}",
                record.display()
            )));
        }
        Ok(_) => {}
        Err(failure) if failure.kind() == io::ErrorKind::NotFound => {}
        Err(failure) => return Err(failure),
    }
    let parent = record
        .parent()
        .ok_or_else(|| error("cleanup record has no parent directory"))?;
    let mut temporary = tempfile::Builder::new()
        .prefix(".hosted-runtime-cleanup.")
        .tempfile_in(parent)?;
    serde_json::to_writer_pretty(&mut temporary, value)?;
    writeln!(temporary)?;
    temporary
        .persist(&record)
        .map_err(|failure| failure.error)?;
    Ok(record)
}

fn record_value(
    source: &Path,
    state: &str,
    isolated: Option<&Path>,
    cleanup_exit_code: i32,
) -> io::Result<Value> {
    let source = source
        .to_str()
        .ok_or_else(|| error("source repository path must be valid UTF-8"))?;
    let isolated = isolated
        .map(|path| {
            path.to_str()
                .ok_or_else(|| error("hosted worktree path must be valid UTF-8"))
        })
        .transpose()?;
    Ok(json!({
        "schemaVersion": 1,
        "state": state,
        "sourceRepository": source,
        "isolatedRepository": isolated,
        "cleanupExitCode": cleanup_exit_code,
    }))
}

fn read_record(source: &Path, input: &Path) -> io::Result<(PathBuf, Value)> {
    let record = record_path(input)?;
    if !fs::symlink_metadata(&record).is_ok_and(|metadata| metadata.is_file()) {
        return Err(error(&format!(
            "cleanup record must be a regular file: {}",
            record.display()
        )));
    }
    let malformed = || error("cleanup record is malformed or belongs to another source repository");
    let value: Value = serde_json::from_slice(&fs::read(&record)?).map_err(|_| malformed())?;
    if value["schemaVersion"].as_f64() != Some(1.0)
        || !value["sourceRepository"]
            .as_str()
            .is_some_and(|path| source.as_os_str() == path)
        || !value["state"].is_string()
        || !value["cleanupExitCode"].is_number()
    {
        return Err(malformed());
    }
    Ok((record, value))
}

fn runner_temp() -> io::Result<PathBuf> {
    env::var_os("RUNNER_TEMP")
        .filter(|path| !path.is_empty())
        .or_else(|| env::var_os("TMPDIR").filter(|path| !path.is_empty()))
        .map_or_else(|| PathBuf::from("/tmp"), PathBuf::from)
        .canonicalize()
}

fn hosted_worktree_paths(record: &Value, allow_missing: bool) -> io::Result<(PathBuf, PathBuf)> {
    let raw = record["isolatedRepository"]
        .as_str()
        .ok_or_else(|| error("hosted worktree path is missing, relative, or unsafe"))?;
    let isolated = Path::new(raw);
    if !isolated.is_absolute() {
        return Err(error(
            "hosted worktree path is missing, relative, or unsafe",
        ));
    }
    let temp = runner_temp()?;
    let parent_boundary =
        || error("hosted worktree is outside its dedicated hosted Runtime temporary parent");
    let parent = isolated.parent().ok_or_else(parent_boundary)?;
    if isolated.file_name().is_none_or(|name| name != "source")
        || parent.parent() != Some(temp.as_path())
        || !parent
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("ai-cockpit-hosted-runtime."))
    {
        return Err(parent_boundary());
    }
    match fs::symlink_metadata(parent) {
        Ok(metadata) if metadata.is_dir() => {
            let canonical_parent = parent.canonicalize()?;
            if canonical_parent != parent {
                return Err(parent_boundary());
            }
        }
        Err(failure) if allow_missing && failure.kind() == io::ErrorKind::NotFound => {}
        _ => return Err(parent_boundary()),
    }
    if parent.join("source") != isolated {
        return Err(error("hosted worktree path is not canonical"));
    }
    match fs::symlink_metadata(isolated) {
        Ok(metadata) if metadata.is_dir() => {
            if isolated.canonicalize()? != isolated {
                return Err(error("hosted worktree path is not canonical"));
            }
        }
        Err(failure) if allow_missing && failure.kind() == io::ErrorKind::NotFound => {}
        _ => {
            return Err(error(
                "hosted worktree path is missing, relative, or unsafe",
            ));
        }
    }
    Ok((isolated.to_path_buf(), parent.to_path_buf()))
}

fn registered_worktree(source: &Path, raw: &str) -> io::Result<bool> {
    let registered = git_bytes(source, &["worktree", "list", "--porcelain", "-z"])?;
    Ok(registered.split(|byte| *byte == 0).any(|line| {
        line.strip_prefix(b"worktree ")
            .is_some_and(|path| path == raw.as_bytes())
    }))
}

fn require_recorded_snapshot(record: &Value, observed_head: &[u8]) -> io::Result<()> {
    let recorded = record
        .get("sourceHead")
        .map(|value| value.as_str().map(str::as_bytes));
    if !recorded_snapshot_matches!(recorded, observed_head.trim_ascii_end()) {
        return Err(error(
            "recorded hosted worktree source snapshot does not match; preserve the path",
        ));
    }
    Ok(())
}

fn bound_worktree(source: &Path, record: &Value) -> io::Result<PathBuf> {
    if record["cleanupExitCode"].as_f64() != Some(0.0) {
        return Err(error(
            "hosted cleanup record has a non-zero producer cleanup status",
        ));
    }
    let (isolated, _) = hosted_worktree_paths(record, false)?;
    let raw = isolated
        .to_str()
        .ok_or_else(|| error("hosted worktree path must be valid UTF-8"))?;

    let source_common = git_common(source)?;
    let worktree_common = git_common(&isolated)?;
    let head = ["rev-parse", "--verify", "HEAD^{commit}"];
    let source_head = git_bytes(source, &head)?;
    let worktree_head = git_bytes(&isolated, &head)?;
    if isolated == source || source_common != worktree_common || source_head != worktree_head {
        return Err(error(
            "hosted worktree is not the source checkout snapshot owned by this job",
        ));
    }

    require_recorded_snapshot(record, &worktree_head)?;
    if !registered_worktree(source, raw)? {
        return Err(error(
            "hosted path is not registered as a linked worktree of the source repository",
        ));
    }
    Ok(isolated)
}

fn remove_preparing_worktree(source: &Path, record: &Value) -> io::Result<i32> {
    let Some(raw) = record["isolatedRepository"].as_str() else {
        return Ok(0);
    };
    let (isolated, parent) = hosted_worktree_paths(record, true)?;
    if registered_worktree(source, raw)? {
        return remove_worktree(source, &bound_worktree(source, record)?);
    }
    match fs::symlink_metadata(&isolated) {
        Ok(metadata) if metadata.is_dir() => {
            if let Err(failure) = fs::remove_dir(&isolated) {
                eprintln!(
                    "could not remove empty partial hosted Runtime worktree directory: {failure}"
                );
                return Ok(1);
            }
        }
        Err(failure) if failure.kind() == io::ErrorKind::NotFound => {}
        _ => {
            eprintln!("partial hosted Runtime worktree path is not a real directory");
            return Ok(1);
        }
    }
    match fs::symlink_metadata(&parent) {
        Ok(metadata) if metadata.is_dir() => {
            if let Err(failure) = fs::remove_dir(&parent) {
                eprintln!(
                    "partial hosted Runtime worktree parent contains unexpected leftovers: {failure}"
                );
                return Ok(1);
            }
        }
        Err(failure) if failure.kind() == io::ErrorKind::NotFound => {}
        _ => {
            eprintln!("partial hosted Runtime worktree parent is not a real directory");
            return Ok(1);
        }
    }
    Ok(0)
}

fn removal_source_binding(source: &Path, isolated: &Path) -> io::Result<Value> {
    let common = git_common(source)?;
    let head = git_bytes(source, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    let head = std::str::from_utf8(&head)
        .map_err(io::Error::other)?
        .trim_end();
    Ok(json!({ "commonDirectory": common, "sourceHead": head, "isolatedRepository": isolated }))
}

fn removal_binding_identity(value: &Value) -> Option<(&str, &str, &str)> {
    let fields = value.as_object()?;
    if fields.len() != 3 {
        return None;
    }
    Some((
        fields.get("commonDirectory")?.as_str()?,
        fields.get("sourceHead")?.as_str()?,
        fields.get("isolatedRepository")?.as_str()?,
    ))
}

fn resume_bound_removal(source: &Path, record: &Value) -> io::Result<i32> {
    let (isolated, parent) = hosted_worktree_paths(record, true)?;
    let raw = isolated
        .to_str()
        .ok_or_else(|| error("hosted worktree path must be valid UTF-8"))?;
    let observed_binding = removal_source_binding(source, &isolated)?;
    let observed = removal_binding_identity(&observed_binding)
        .ok_or_else(|| error("could not observe the source snapshot for worktree removal"))?;
    require_recorded_snapshot(record, observed.1.as_bytes())?;
    let recorded = record
        .get("removalBinding")
        .and_then(removal_binding_identity);
    let registered = registered_worktree(source, raw)?;
    let target = match fs::symlink_metadata(&isolated) {
        Ok(_) => TargetObservation::Present,
        Err(failure) if failure.kind() == io::ErrorKind::NotFound => TargetObservation::Absent,
        Err(failure) => return Err(failure),
    };
    let (retry, finish_absent) = hosted_removal_route!(
        record["state"].as_str(),
        recorded,
        observed,
        record["cleanupExitCode"].as_f64(),
        0.0,
        registered,
        target
    );
    if retry {
        return remove_worktree(source, &bound_worktree(source, record)?);
    }
    if !finish_absent {
        return Err(error(
            "hosted worktree removal intent or observed state does not match; preserve the path",
        ));
    }
    match fs::remove_dir(&parent) {
        Ok(()) => Ok(0),
        Err(failure) if failure.kind() == io::ErrorKind::NotFound => Ok(0),
        Err(failure) => {
            eprintln!("hosted Runtime temporary parent contains unexpected leftovers: {failure}");
            Ok(1)
        }
    }
}

fn remove_worktree(source: &Path, isolated: &Path) -> io::Result<i32> {
    let status = match git(source)
        .args(["worktree", "remove", "--force"])
        .arg(isolated)
        .stdout(Stdio::null())
        .status()
    {
        Ok(status) => status,
        Err(error) => {
            eprintln!("could not start Git to remove hosted worktree: {error}");
            return Ok(if error.kind() == io::ErrorKind::NotFound {
                127
            } else {
                126
            });
        }
    };
    if !status.success() {
        return Ok(crate::no_warnings::child_exit_code(&status));
    }
    if isolated.is_dir()
        && let Err(error) = fs::remove_dir(isolated)
    {
        eprintln!("could not remove hosted Runtime worktree directory: {error}");
        return Ok(1);
    }
    let parent = isolated.parent().expect("validated worktree parent");
    if let Err(error) = fs::remove_dir(parent) {
        eprintln!("hosted Runtime temporary parent contains unexpected leftovers: {error}");
        for entry in fs::read_dir(parent).into_iter().flatten().flatten() {
            let path = entry.path();
            eprintln!("{}", path.display());
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                for child in fs::read_dir(path).into_iter().flatten().flatten() {
                    eprintln!("{}", child.path().display());
                }
            }
        }
        return Ok(1);
    }
    Ok(0)
}

fn write_creation_log(path: &Path, output: &[u8]) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_file() => {
            return Err(error("hosted worktree creation log must be a regular file"));
        }
        Ok(_) => {}
        Err(failure) if failure.kind() == io::ErrorKind::NotFound => {}
        Err(failure) => return Err(failure),
    }
    let mut log = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(path)?;
    log.write_all(output)
}

fn record_preparation(
    source: &Path,
    record_path: &Path,
    record: &mut Value,
    state: &str,
    isolated: Option<&Path>,
    cleanup_exit_code: i32,
    source_head: Option<&str>,
) -> io::Result<()> {
    *record = record_value(source, state, isolated, cleanup_exit_code)?;
    if let Some(head) = source_head {
        record["sourceHead"] = json!(head);
    }
    write_record(record_path, record)?;
    Ok(())
}

fn check_source_clean(source: &Path) -> Result<(), String> {
    let tracked = git(source)
        .args(["diff", "--quiet", "HEAD", "--"])
        .status()
        .map_err(|failure| format!("could not check tracked source changes: {failure}"))?;
    if !tracked.success() {
        return Err(
            "source checkout has tracked changes; refusing to verify a different committed snapshot"
                .into(),
        );
    }
    let untracked = git_bytes(source, &["ls-files", "--others", "--exclude-standard"])
        .map_err(|failure| format!("could not check untracked source files: {failure}"))?;
    if !untracked.is_empty() {
        return Err(format!(
            "source checkout has untracked files; refusing to verify a different committed snapshot:\n{}",
            String::from_utf8_lossy(&untracked).trim_end()
        ));
    }
    Ok(())
}

fn prepare_worktree(source_input: &Path, record_input: &Path, log_path: &Path) -> io::Result<i32> {
    let source = source_input.canonicalize()?;
    let record_file = record_path(record_input)?;
    match fs::symlink_metadata(&record_file) {
        Ok(_) => {
            let (_, prior) = read_record(&source, &record_file)?;
            if prior["isolatedRepository"].is_string() && prior["state"] != "removed" {
                return Err(error(
                    "existing hosted worktree cleanup record is not complete; retry cleanup before preparing again",
                ));
            }
        }
        Err(failure) if failure.kind() == io::ErrorKind::NotFound => {}
        Err(failure) => return Err(failure),
    }
    let mut record = record_value(&source, "preparing", None, 0)?;
    write_record(&record_file, &record)?;
    let finish_prepare_failure =
        |record: &mut Value, state, isolated, code, head, message: &str| {
            record_preparation(&source, &record_file, record, state, isolated, code, head)?;
            eprintln!("{message}");
            println!("{record}");
            Ok(1)
        };

    if let Err(message) = check_source_clean(&source) {
        return finish_prepare_failure(&mut record, "failed_precondition", None, 0, None, &message);
    }

    let source_head_bytes = match git_bytes(&source, &["rev-parse", "--verify", "HEAD^{commit}"]) {
        Ok(bytes) => bytes,
        Err(failure) => {
            return finish_prepare_failure(
                &mut record,
                "failed_to_resolve_source_head",
                None,
                0,
                None,
                &failure.to_string(),
            );
        }
    };
    let source_head = std::str::from_utf8(&source_head_bytes)
        .map_err(io::Error::other)?
        .trim_end()
        .to_owned();
    if source_head.is_empty() {
        return finish_prepare_failure(
            &mut record,
            "failed_to_resolve_source_head",
            None,
            0,
            None,
            "source checkout has no resolvable commit",
        );
    }

    let temp = match runner_temp() {
        Ok(path) => path,
        Err(failure) => {
            return finish_prepare_failure(
                &mut record,
                "failed_to_create_parent",
                None,
                0,
                Some(&source_head),
                &format!("could not resolve hosted Runtime temporary directory: {failure}"),
            );
        }
    };
    let parent_lease = match tempfile::Builder::new()
        .prefix("ai-cockpit-hosted-runtime.")
        .tempdir_in(&temp)
    {
        Ok(parent) => parent,
        Err(failure) => {
            return finish_prepare_failure(
                &mut record,
                "failed_to_create_parent",
                None,
                0,
                Some(&source_head),
                &format!("could not create hosted Runtime temporary parent: {failure}"),
            );
        }
    };
    let parent = parent_lease.path().canonicalize()?;
    let isolated = parent.join("source");
    record_preparation(
        &source,
        &record_file,
        &mut record,
        "preparing",
        Some(&isolated),
        0,
        Some(&source_head),
    )?;
    let _parent_path = parent_lease.keep();

    let add = git(&source)
        .args(["worktree", "add", "--detach"])
        .arg(&isolated)
        .arg(&source_head)
        .output();
    let add_output = match add {
        Ok(output) => {
            let mut bytes = output.stdout.clone();
            bytes.extend_from_slice(&output.stderr);
            if let Err(failure) = write_creation_log(log_path, &bytes) {
                let cleanup_status = remove_preparing_worktree(&source, &record).unwrap_or(1);
                let state = if cleanup_status == 0 {
                    "removed"
                } else {
                    "failed"
                };
                return finish_prepare_failure(
                    &mut record,
                    state,
                    Some(&isolated),
                    cleanup_status,
                    Some(&source_head),
                    &format!("could not write hosted worktree creation log: {failure}"),
                );
            }
            output
        }
        Err(failure) => {
            let _ = write_creation_log(log_path, failure.to_string().as_bytes());
            let cleanup_status = remove_preparing_worktree(&source, &record).unwrap_or(1);
            let state = if cleanup_status == 0 {
                "removed"
            } else {
                "failed"
            };
            return finish_prepare_failure(
                &mut record,
                state,
                Some(&isolated),
                cleanup_status,
                Some(&source_head),
                &format!("could not start git worktree add: {failure}"),
            );
        }
    };
    if !add_output.status.success() {
        let cleanup_status = remove_preparing_worktree(&source, &record).unwrap_or(1);
        let state = if cleanup_status == 0 {
            "removed"
        } else {
            "failed"
        };
        return finish_prepare_failure(
            &mut record,
            state,
            Some(&isolated),
            cleanup_status,
            Some(&source_head),
            &format!("git worktree add failed: {}", add_output.status),
        );
    }
    if let Err(failure) = bound_worktree(&source, &record) {
        let cleanup_status = remove_preparing_worktree(&source, &record).unwrap_or(1);
        let state = if cleanup_status == 0 {
            "removed"
        } else {
            "failed"
        };
        return finish_prepare_failure(
            &mut record,
            state,
            Some(&isolated),
            cleanup_status,
            Some(&source_head),
            &format!("created hosted worktree failed its source binding: {failure}"),
        );
    }
    record_preparation(
        &source,
        &record_file,
        &mut record,
        "created",
        Some(&isolated),
        0,
        Some(&source_head),
    )?;
    println!("{record}");
    Ok(0)
}

pub(crate) fn run_prepare(arguments: impl Iterator<Item = OsString>) -> i32 {
    let arguments = arguments.collect::<Vec<_>>();
    let [source, record, log] = arguments.as_slice() else {
        eprintln!(
            "usage: ai-cockpit __hosted-worktree-prepare <source-repository> <cleanup-record> <creation-log>"
        );
        return 2;
    };
    match prepare_worktree(Path::new(source), Path::new(record), Path::new(log)) {
        Ok(code) => code,
        Err(failure) => {
            eprintln!("{failure}");
            2
        }
    }
}

#[derive(Clone, Copy)]
enum CleanupAction {
    Resolve,
    Defer,
    Remove,
}

fn consumer_repository(source: &Path, record: &Value) -> io::Result<PathBuf> {
    if record["state"] == "deferred_for_consumer" {
        bound_worktree(source, record)
    } else {
        Ok(source.to_owned())
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn resolve_consumer_repository(source: &Path, receipt: &Path) -> io::Result<PathBuf> {
    let source = source.canonicalize()?;
    let (_, record) = read_record(&source, receipt)?;
    consumer_repository(&source, &record)
}

fn run_cleanup(source: &Path, input: &Path, action: CleanupAction) -> io::Result<i32> {
    let source = source.canonicalize()?;
    let (record_path, mut record) = read_record(&source, input)?;
    let deferred = record["state"] == "deferred_for_consumer";
    let created = record["state"] == "created";
    let preparing = record["state"] == "preparing";
    let removing = record["state"] == "removing";
    match action {
        CleanupAction::Resolve => {
            println!("{}", consumer_repository(&source, &record)?.display());
            Ok(0)
        }
        CleanupAction::Defer => {
            if !created {
                return Err(error("only a created hosted worktree can be deferred"));
            }
            bound_worktree(&source, &record)?;
            record["state"] = json!("deferred_for_consumer");
            write_record(&record_path, &record)?;
            Ok(0)
        }
        CleanupAction::Remove => {
            if record["state"] == "failed" {
                eprintln!("previous hosted Runtime cleanup failed; retained evidence is unchanged");
                return Ok(1);
            }
            if !created && !deferred && !preparing && !removing {
                return Ok(0);
            }
            let status = if preparing {
                remove_preparing_worktree(&source, &record)?
            } else if removing {
                resume_bound_removal(&source, &record)?
            } else {
                let isolated = bound_worktree(&source, &record)?;
                record["removalBinding"] = removal_source_binding(&source, &isolated)?;
                record["state"] = json!("removing");
                write_record(&record_path, &record)?;
                remove_worktree(&source, &isolated)?
            };
            let isolated = record["isolatedRepository"]
                .as_str()
                .unwrap_or("")
                .to_owned();
            record["state"] = json!(if status == 0 { "removed" } else { "failed" });
            record["cleanupExitCode"] = json!(status);
            write_record(&record_path, &record)?;
            if status != 0 {
                eprintln!("failed to remove hosted Runtime worktree (exit {status}): {isolated}");
                return Ok(1);
            }
            Ok(0)
        }
    }
}

pub(crate) fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    let arguments = arguments.collect::<Vec<_>>();
    let (action, source, record) = match arguments.as_slice() {
        [flag, source, record] if flag == "--resolve" => (CleanupAction::Resolve, source, record),
        [flag, source, record] if flag == "--defer" => (CleanupAction::Defer, source, record),
        [source, record] => (CleanupAction::Remove, source, record),
        _ => {
            eprintln!(
                "usage: ai-cockpit __hosted-worktree-cleanup [--resolve|--defer] <source-repository> <cleanup-record>"
            );
            return 2;
        }
    };
    match run_cleanup(Path::new(source), Path::new(record), action) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error}");
            2
        }
    }
}
