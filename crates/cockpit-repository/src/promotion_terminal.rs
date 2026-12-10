mod finalization;

use super::promotion_evidence_input::{
    read_promotion_evidence_input, read_promotion_json, require,
};
use cockpit_core::Digest;
use cockpit_verification::promotion_projection::{
    ProjectionReferences, bounded_status_projection, projection_documents,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const VERSIONED_CONTEXT_FIELDS: [&str; 6] = [
    "baseBranch",
    "baseRemote",
    "branch",
    "provider",
    "pullRequest",
    "worktree",
];

static NEXT_PROMOTION_WRITE_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromotionTerminalEvidence {
    work_item_id: String,
    repository_id: String,
    archive_path: String,
    evidence_path: String,
    finalization_path: Option<String>,
    close_path: String,
    recovery_path: Option<String>,
}

#[derive(Serialize)]
pub struct PromotionTerminalError {
    message: String,
    diagnostic: Option<Box<Value>>,
}

impl From<String> for PromotionTerminalError {
    fn from(message: String) -> Self {
        let message = match message
            .split_once(": malformed JSON: duplicate JSON object key: ")
            .and_then(|(_, error)| error.rsplit_once(" at line "))
        {
            Some((key, _)) => format!("malformed JSON: duplicate key {}", python_string_repr(key)),
            None => message,
        };
        Self {
            message,
            diagnostic: None,
        }
    }
}

fn python_string_repr(value: &str) -> String {
    let quote = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut output = String::with_capacity(value.len() + 2);
    output.push(quote);
    for character in value.chars() {
        match character {
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            character if character == quote => {
                output.push('\\');
                output.push(character);
            }
            character if character.is_control() => {
                let code = character as u32;
                if code <= 0xff {
                    output.push_str(&format!("\\x{code:02x}"));
                } else if code <= 0xffff {
                    output.push_str(&format!("\\u{code:04x}"));
                } else {
                    output.push_str(&format!("\\U{code:08x}"));
                }
            }
            character => output.push(character),
        }
    }
    output.push(quote);
    output
}

impl From<&str> for PromotionTerminalError {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

struct TerminalSubject<'a> {
    root: &'a Path,
    id: &'a str,
    repository_id: &'a str,
    base_revision: &'a str,
    contract_digest: String,
}

impl TerminalSubject<'_> {
    fn decision_path(&self, suffix: &str) -> String {
        format!(".ai/decisions/{}.{suffix}.json", self.id)
    }

    fn versions(&self, stem: &str) -> Result<Vec<String>, String> {
        decision_versions(self.root, self.id, stem)
    }

    fn is_present(&self, relative: &str) -> bool {
        fs::symlink_metadata(self.root.join(relative)).is_ok()
    }
}

pub(super) fn decision_versions(root: &Path, id: &str, stem: &str) -> Result<Vec<String>, String> {
    let directory = root.join(".ai/decisions");
    let prefix = format!("{id}.{stem}.");
    let mut paths = Vec::new();
    let entries =
        fs::read_dir(&directory).map_err(|error| format!("{}: {error}", directory.display()))?;
    for entry in entries {
        let name = entry.map_err(|error| error.to_string())?.file_name();
        if let Some(name) = name.to_str()
            && name
                .strip_prefix(&prefix)
                .is_some_and(|suffix| suffix.ends_with(".json"))
        {
            paths.push(format!(".ai/decisions/{name}"));
        }
    }
    paths.sort();
    Ok(paths)
}

fn canonical_digest(value: &Value) -> Result<String, String> {
    cockpit_protocol::digest_json(value)
        .map(|digest| digest.to_string())
        .map_err(|error| error.to_string())
}

pub(super) fn matching_version(path: &str, prefix: &str, value: &Value) -> Result<bool, String> {
    let digest = canonical_digest(value)?;
    Ok(path == format!("{prefix}.{}.json", digest.trim_start_matches("sha256:")))
}

fn nonblank(value: &Value) -> bool {
    value.as_str().is_some_and(|value| {
        !value
            .trim_matches(|c: char| c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}'))
            .is_empty()
    })
}

fn nonempty(value: &Value) -> bool {
    value.as_str().is_some_and(|value| !value.is_empty())
}

fn exact_fields(value: &Value, fields: &[&str]) -> bool {
    value.as_object().is_some_and(|object| {
        object.len() == fields.len() && fields.iter().all(|field| object.contains_key(*field))
    })
}

fn concrete_context(value: &Value) -> bool {
    value.as_str().is_some_and(|value| {
        !matches!(value, "unknown" | "pending") && !value.starts_with("pending:")
    })
}

fn complete_context(context: &Value) -> bool {
    exact_fields(context, &VERSIONED_CONTEXT_FIELDS)
        && VERSIONED_CONTEXT_FIELDS
            .iter()
            .all(|field| nonblank(&context[*field]))
}

fn is_lower_hex(value: &str, lengths: &[usize]) -> bool {
    lengths.contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn archived_handoff(
    subject: &TerminalSubject<'_>,
    contract: &Value,
) -> Result<Option<Value>, String> {
    let path = subject.decision_path("resource-context");
    if !subject.is_present(&path) {
        return Ok(None);
    }
    require(
        [".ai", ".ai/decisions"].into_iter().all(|relative| {
            !fs::symlink_metadata(subject.root.join(relative))
                .is_ok_and(|metadata| metadata.file_type().is_symlink())
        }),
        "resource context binding parent must not be a symlink",
    )?;
    let binding = read_promotion_json(subject.root, &path)?;
    require(
        exact_fields(
            &binding,
            &[
                "schemaVersion",
                "operation",
                "repositoryId",
                "workItemId",
                "contractDigest",
                "archiveManifestDigest",
                "resourceContext",
                "runtimeVersion",
                "runtimeDigest",
                "recordedAt",
            ],
        ),
        "resource context binding fields are invalid",
    )?;
    let identity_matches = binding["schemaVersion"].as_u64() == Some(1)
        && binding["operation"] == "resource_context_binding"
        && binding["repositoryId"] == subject.repository_id
        && binding["workItemId"] == subject.id
        && binding["contractDigest"] == subject.contract_digest;
    require(
        identity_matches
            && binding["archiveManifestDigest"]
                == Digest::sha256_bytes(
                    &fs::read(subject.root.join(format!(
                        ".ai/work-items/archive/{}.archive.json",
                        subject.id
                    )))
                    .map_err(|error| error.to_string())?,
                )
                .to_string(),
        "resource context binding identity or archive digest mismatch",
    )?;
    require(
        nonblank(&binding["runtimeVersion"])
            && binding["runtimeDigest"]
                .as_str()
                .and_then(|value| value.strip_prefix("sha256:"))
                .is_some_and(|value| is_lower_hex(value, &[64]))
            && nonblank(&binding["recordedAt"]),
        "resource context binding Runtime metadata is invalid",
    )?;
    let context = &binding["resourceContext"];
    require(
        complete_context(context),
        "resource context binding must contain six complete identity fields",
    )?;
    require(
        ["baseBranch", "baseRemote", "provider", "pullRequest"]
            .iter()
            .all(|field| concrete_context(&context[*field])),
        "resource context binding must not be provisional",
    )?;
    require(
        contract["resourceContext"].is_null() || contract["resourceContext"] == *context,
        "resource context binding conflicts with archived Contract",
    )?;
    Ok(Some(context.clone()))
}

pub(super) fn legacy_sequence(value: &Value, sequence: u64) -> bool {
    value.as_u64() == Some(sequence)
        || value.as_f64().is_some_and(|value| value == sequence as f64)
        || (sequence <= 1 && value.as_bool() == Some(sequence == 1))
}

pub(super) fn recovery_binds_promotion(recovery: &Value, id: &str, repository_id: &str) -> bool {
    legacy_sequence(&recovery["schemaVersion"], 1)
        && recovery["workItemId"] == id
        && recovery["predecessorWorkItemId"] == id
        && nonempty(&recovery["successorWorkItemId"])
        && matches!(
            recovery["decision"].as_str(),
            Some("successor" | "supersede")
        )
        && recovery["repositoryId"] == repository_id
        && recovery["evidenceRefs"]
            .as_array()
            .is_some_and(|refs| !refs.is_empty() && refs.iter().all(nonempty))
        && nonblank(&recovery["reason"])
}

fn selected_recovery(subject: &TerminalSubject<'_>) -> Result<Option<String>, String> {
    let canonical = subject.decision_path("recovery");
    for path in std::iter::once(canonical.clone()).chain(subject.versions("recovery")?) {
        let Ok(recovery) = read_promotion_json(subject.root, &path) else {
            continue;
        };
        if !recovery_binds_promotion(&recovery, subject.id, subject.repository_id) {
            continue;
        }
        if path == canonical
            || matching_version(&path, canonical.trim_end_matches(".json"), &recovery)?
        {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

fn confirm_close(
    subject: &TerminalSubject<'_>,
    close: &Value,
    close_path: &str,
    evidence_path: &str,
    superseded: bool,
) -> Result<(), PromotionTerminalError> {
    require(
        close["workItemId"] == subject.id && close["repositoryId"] == subject.repository_id,
        "close identity mismatch",
    )?;
    let error =
        |message: &str, field: &str, expected: Value, actual: &Value| PromotionTerminalError {
            message: message.into(),
            diagnostic: Some(Box::new(json!({
                "file": close_path, "field": field, "expected": expected, "actual": actual,
            }))),
        };
    for (field, expected, message) in [
        ("state", "closed", "close state is not closed"),
        (
            "decisionState",
            "confirmed",
            "close decisionState is not confirmed",
        ),
    ] {
        if close[field] != expected {
            return Err(error(message, field, json!(expected), &close[field]));
        }
    }
    let decisions: &[&str] = if superseded {
        &["approved", "confirmed", "superseded"]
    } else {
        &["approved", "confirmed"]
    };
    let valid_choice = |value: &Value| {
        value
            .as_str()
            .is_some_and(|choice| decisions.contains(&choice))
    };
    if !valid_choice(&close["humanDecision"]) {
        return Err(error(
            "close is not a confirmed approved/confirmed decision",
            "humanDecision",
            json!(decisions),
            &close["humanDecision"],
        ));
    }
    let structured = &close["structuredDecision"];
    if !structured.is_object() {
        return Err(error(
            "structured close decision is missing",
            "structuredDecision",
            json!("object with decision approved or confirmed"),
            structured,
        ));
    }
    if !valid_choice(&structured["decision"]) {
        return Err(error(
            "structured close decision is not approved/confirmed",
            "structuredDecision.decision",
            json!(decisions),
            &structured["decision"],
        ));
    }
    require(
        structured["evidenceRefs"]
            .as_array()
            .is_some_and(|refs| !refs.is_empty() && refs.iter().all(nonblank)),
        "structured close decision references are incomplete",
    )?;
    let bindings = &close["finalReport"]["bindings"];
    require(
        bindings["workItemId"] == subject.id
            && bindings["repositoryId"] == subject.repository_id
            && references(&bindings["evidenceRefs"], evidence_path),
        "close final report bindings are incomplete",
    )?;
    Ok(())
}

fn references(value: &Value, reference: &str) -> bool {
    value
        .as_array()
        .is_some_and(|refs| refs.iter().any(|value| value == reference))
}

fn confirm_recovery(
    subject: &TerminalSubject<'_>,
    selected: Option<String>,
    superseded: bool,
) -> Result<Option<String>, String> {
    let path = selected.or_else(|| {
        let canonical = subject.decision_path("recovery");
        subject.is_present(&canonical).then_some(canonical)
    });
    let Some(path) = path else {
        require(
            !superseded,
            "superseded close requires a valid recovery decision",
        )?;
        return Ok(None);
    };
    let recovery = read_promotion_json(subject.root, &path)?;
    require(
        recovery["workItemId"] == subject.id
            && recovery["predecessorWorkItemId"] == subject.id
            && recovery["repositoryId"] == subject.repository_id,
        "recovery identity mismatch",
    )?;
    match (superseded, recovery["decision"].as_str()) {
        (_, Some("supersede")) | (false, Some("successor")) => Ok(Some(path)),
        (false, Some("retry")) => Ok(None),
        (true, _) => Err("superseded close requires a supersede recovery decision".into()),
        _ => Err("recovery identity mismatch".into()),
    }
}

pub fn validate_promotion_terminal(
    root: &Path,
    work_item_id: &str,
) -> Result<PromotionTerminalEvidence, PromotionTerminalError> {
    let input = read_promotion_evidence_input(root, work_item_id)?;
    let subject = TerminalSubject {
        root,
        id: work_item_id,
        repository_id: &input.repository_id,
        base_revision: &input.base_revision,
        contract_digest: input.contract_digest.to_string(),
    };
    let contract: Value =
        serde_json::from_str(&input.contract_json).map_err(|error| error.to_string())?;
    let close: Value =
        serde_json::from_str(&input.close_json).map_err(|error| error.to_string())?;
    let handoff = archived_handoff(&subject, &contract)?;
    let recovery = selected_recovery(&subject)?;
    let superseded = close["humanDecision"] == "superseded"
        || close["structuredDecision"]["decision"] == "superseded";
    if superseded {
        require(
            close["humanDecision"] == "superseded"
                && close["structuredDecision"]["decision"] == "superseded",
            "superseded close decision is inconsistent",
        )?;
        require(
            recovery.is_some(),
            "superseded close requires a valid recovery decision",
        )?;
    }
    let finalization =
        finalization::validate(&subject, &contract, &close, handoff.as_ref(), superseded)?;
    confirm_close(
        &subject,
        &close,
        &input.close_path,
        &input.evidence_path,
        superseded,
    )?;
    let recovery = confirm_recovery(&subject, recovery, superseded)?;
    Ok(PromotionTerminalEvidence {
        work_item_id: work_item_id.into(),
        repository_id: input.repository_id,
        archive_path: input.contract_path,
        evidence_path: input.evidence_path,
        finalization_path: finalization,
        close_path: input.close_path,
        recovery_path: recovery,
    })
}

pub fn check_promotion_documents(
    root: &Path,
    work_item_id: &str,
) -> Result<Value, PromotionTerminalError> {
    let evidence = validate_promotion_terminal(root, work_item_id)?;
    let references: ProjectionReferences = serde_json::from_value(json!({
        "workItemId": evidence.work_item_id,
        "archive": evidence.archive_path,
        "verification": evidence.evidence_path,
        "finalization": evidence.finalization_path,
        "close": evidence.close_path,
        "recovery": evidence.recovery_path,
    }))
    .map_err(|error| PromotionTerminalError::from(error.to_string()))?;
    let documents =
        projection_documents(root, &references).map_err(PromotionTerminalError::from)?;
    let mut changed_paths = Vec::new();
    for suffix in ["", ".zh-CN", ".ja"] {
        for path in [
            format!("docs/work-items/{work_item_id}{suffix}.md"),
            format!("docs/reference/reference-parity{suffix}.md"),
        ] {
            let document = documents.get(&path).ok_or_else(|| {
                PromotionTerminalError::from("incomplete native promotion projection output")
            })?;
            if document.current != document.expected {
                changed_paths.push(path);
            }
        }
    }
    let self_terminal = if changed_paths.is_empty() {
        false
    } else {
        read_promotion_evidence_input(root, work_item_id)
            .ok()
            .and_then(|input| serde_json::from_str::<Value>(&input.contract_json).ok())
            .and_then(|contract| contract.get("scope").cloned())
            .is_some_and(|scope| {
                bounded_status_projection(work_item_id, &scope)
                    && changed_paths.iter().all(|path| {
                        documents
                            .get(path)
                            .is_some_and(|document| document.pending_matches)
                    })
            })
    };
    if !changed_paths.is_empty() && !self_terminal {
        return Err(PromotionTerminalError::from(format!(
            "{work_item_id}: promotion required for {}",
            changed_paths.join(", ")
        )));
    }
    Ok(json!({
        "changedPaths": changed_paths,
        "mode": "check",
        "state": if self_terminal { "self_terminal" } else { "current" },
        "terminalEvidence": {
            "archive": evidence.archive_path,
            "close": evidence.close_path,
            "finalization": evidence.finalization_path,
            "verification": evidence.evidence_path,
        },
        "workItemId": evidence.work_item_id,
    }))
}

pub fn promote_promotion_documents(
    root: &Path,
    work_item_id: &str,
) -> Result<Value, PromotionTerminalError> {
    let evidence = validate_promotion_terminal(root, work_item_id)?;
    let references: ProjectionReferences = serde_json::from_value(json!({
        "workItemId": evidence.work_item_id,
        "archive": evidence.archive_path,
        "verification": evidence.evidence_path,
        "finalization": evidence.finalization_path,
        "close": evidence.close_path,
        "recovery": evidence.recovery_path,
    }))
    .map_err(|error| PromotionTerminalError::from(error.to_string()))?;
    let documents =
        projection_documents(root, &references).map_err(PromotionTerminalError::from)?;
    let mut changed_paths = Vec::new();
    let mut writes = Vec::new();
    for suffix in ["", ".zh-CN", ".ja"] {
        for relative in [
            format!("docs/work-items/{work_item_id}{suffix}.md"),
            format!("docs/reference/reference-parity{suffix}.md"),
        ] {
            let document = documents.get(&relative).ok_or_else(|| {
                PromotionTerminalError::from("incomplete native promotion projection output")
            })?;
            if document.current != document.expected {
                changed_paths.push(relative.clone());
                writes.push((root.join(relative), document.expected.as_bytes().to_vec()));
            }
        }
    }
    atomic_replace_promotion_documents(&writes)?;
    Ok(json!({
        "changedPaths": changed_paths,
        "mode": "write",
        "state": if writes.is_empty() { "current" } else { "promoted" },
        "terminalEvidence": {
            "archive": evidence.archive_path,
            "close": evidence.close_path,
            "finalization": evidence.finalization_path,
            "verification": evidence.evidence_path,
        },
        "workItemId": evidence.work_item_id,
    }))
}

fn remove_promotion_temporaries(pending: &[(PathBuf, PathBuf)]) {
    for (_, temporary) in pending {
        let _ = fs::remove_file(temporary);
    }
}

fn atomic_replace_promotion_documents(
    writes: &[(PathBuf, Vec<u8>)],
) -> Result<(), PromotionTerminalError> {
    let mut pending = Vec::with_capacity(writes.len());
    for (target, contents) in writes {
        let metadata = match fs::symlink_metadata(target) {
            Ok(metadata) => metadata,
            Err(error) => {
                remove_promotion_temporaries(&pending);
                return Err(PromotionTerminalError::from(format!(
                    "{}: {error}",
                    target.display()
                )));
            }
        };
        if !metadata.file_type().is_file() {
            remove_promotion_temporaries(&pending);
            return Err(PromotionTerminalError::from(format!(
                "{}: must be a regular non-symlink file",
                target.display()
            )));
        }
        let Some(parent) = target.parent() else {
            remove_promotion_temporaries(&pending);
            return Err(PromotionTerminalError::from(format!(
                "{}: parent directory is missing",
                target.display()
            )));
        };
        let Some(name) = target.file_name().and_then(|name| name.to_str()) else {
            remove_promotion_temporaries(&pending);
            return Err(PromotionTerminalError::from(format!(
                "{}: file name must be valid UTF-8",
                target.display()
            )));
        };
        let (temporary, mut file) = loop {
            let sequence = NEXT_PROMOTION_WRITE_ID.fetch_add(1, Ordering::Relaxed);
            let temporary = parent.join(format!(".{name}.{}.{}.tmp", std::process::id(), sequence));
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
            {
                Ok(file) => break (temporary, file),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    remove_promotion_temporaries(&pending);
                    return Err(PromotionTerminalError::from(format!(
                        "{}: {error}",
                        temporary.display()
                    )));
                }
            }
        };
        let staged = file
            .write_all(contents)
            .and_then(|()| file.flush())
            .and_then(|()| file.set_permissions(metadata.permissions()))
            .and_then(|()| file.sync_all());
        drop(file);
        if let Err(error) = staged {
            let _ = fs::remove_file(&temporary);
            remove_promotion_temporaries(&pending);
            return Err(PromotionTerminalError::from(format!(
                "{}: {error}",
                temporary.display()
            )));
        }
        pending.push((target.clone(), temporary));
    }
    for (target, temporary) in &pending {
        if let Err(error) = fs::rename(temporary, target) {
            remove_promotion_temporaries(&pending);
            return Err(PromotionTerminalError::from(format!(
                "{}: {error}",
                target.display()
            )));
        }
    }
    Ok(())
}
