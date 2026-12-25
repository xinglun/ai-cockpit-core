mod active_parity;
mod archive_digests;
mod hosted_archive;

#[cfg(test)]
pub(crate) fn fixture_proves_resource_closure(
    root: &std::path::Path,
    id: &str,
    context: &cockpit_protocol::ResourceFinalizationContext,
) -> bool {
    let manifest =
        crate::read_json(&root.join(format!(".ai/work-items/archive/{id}.archive.json")))
            .expect("read closed fixture manifest");
    let close = crate::read_json(&root.join(format!(".ai/decisions/{id}.close.json")))
        .expect("read fixture close decision");
    matches!(
        hosted_archive::proves_resource_closure(
            root,
            id,
            &crate::repository_id(root).to_string(),
            context,
            &manifest,
            &close,
            None,
        ),
        hosted_archive::ResourceClosureProof::Proven
    )
}

mod json_diagnostic;
mod ordinary_attached_report;
mod scope_pattern;
mod timestamp;

use super::legacy_closeout_source::read_regular_cap_bounded;
use super::open_cap_directory_nofollow_strict;
use super::promotion_evidence_input::{
    closed_promotion_candidates, python_non_finite_constants_as_zero, read_promotion_json,
    read_promotion_source,
};
use super::promotion_terminal::{
    PromotionTerminalError, check_promotion_documents, decision_versions, legacy_sequence,
    matching_version, recovery_binds_promotion,
};
use super::reject_duplicate_json_keys;
use cap_std::{ambient_authority, fs::Dir};
use chrono::NaiveDateTime;
use cockpit_protocol::ReleaseRequest;
use cockpit_verification::gate_plan::GatePlan;
use cockpit_verification::parity_inputs::{PARITY_PAGES, registration_tokens};
use cockpit_verification::parity_inputs::{
    governance_rows, governance_short_work_item_id, governance_status_cell,
};
use scope_pattern::ScopePattern;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::ErrorKind,
    path::Path,
};
use timestamp::TimestampError;

const PROJECT: &str = ".ai/project.json";
const POLICY: &str = ".ai/project/documentation-policy.json";
const CAPABILITIES: &str = ".ai/project/capabilities.json";
const EFFECTIVE: &str = "effectiveFromContractCreatedAt";

#[derive(Serialize)]
#[serde(tag = "state", content = "value", rename_all = "snake_case")]
pub enum PromotionRead<T> {
    Native(T),
    Legacy(&'static str),
}

enum SelectionFailure {
    Invalid(String),
    Legacy(&'static str),
}

impl From<String> for SelectionFailure {
    fn from(message: String) -> Self {
        Self::Invalid(message)
    }
}

type ReadResult<T> = Result<T, SelectionFailure>;

fn report<T>(result: ReadResult<T>) -> Result<PromotionRead<T>, String> {
    match result {
        Ok(data) => Ok(PromotionRead::Native(data)),
        Err(SelectionFailure::Legacy(reason)) => Ok(PromotionRead::Legacy(reason)),
        Err(SelectionFailure::Invalid(error)) => Err(error),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromotionPolicy {
    repository_id: String,
    default_projection: ProjectionDefault,
    required_modes: Vec<String>,
    required_operations: Vec<String>,
    preserve_existing_registrations: bool,
    effective_from_contract_created_at: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum ProjectionDefault {
    Derived,
    Required,
}

fn irregular_file(error: &str) -> bool {
    error.ends_with(": must be a regular non-symlink file")
}

fn selection_json(root: &Path, relative: &str, policy: bool) -> ReadResult<Value> {
    let bytes = read_promotion_source(root, relative)?;
    let text = String::from_utf8(bytes)
        .map_err(|_| SelectionFailure::Legacy("legacy JSON text decoding"))?;
    let text = cockpit_verification::text_normalization::normalize_text_line_endings(&text);
    let mut normalized = None;
    let value = match serde_json::from_str::<Value>(&text) {
        Ok(value) => Some(value),
        Err(_) if relative == PROJECT => {
            normalized = python_non_finite_constants_as_zero(&text);
            normalized
                .as_deref()
                .and_then(|text| serde_json::from_str::<Value>(text).ok())
        }
        Err(_) => None,
    };
    let duplicate_check_text = normalized.as_deref().unwrap_or(&text);
    if let Some(value) = value
        && reject_duplicate_json_keys(duplicate_check_text.as_bytes()).is_ok()
    {
        if value.is_object() {
            return Ok(value);
        }
        let message = if policy {
            "expected a JSON object"
        } else {
            "malformed JSON: top level must be an object"
        };
        return Err(format!("{}: {message}", root.join(relative).display()).into());
    }
    let diagnostic = json_diagnostic::diagnostic(&text)
        .ok_or(SelectionFailure::Legacy("legacy JSON representation"))?;
    let error = if diagnostic.starts_with("duplicate JSON key: ") {
        diagnostic
    } else {
        format!(
            "{}: malformed JSON: {diagnostic}",
            root.join(relative).display()
        )
    };
    Err(error.into())
}

fn policy_json(root: &Path, relative: &str) -> ReadResult<Value> {
    selection_json(root, relative, true)
}

fn timestamp(value: &str, label: &str) -> ReadResult<NaiveDateTime> {
    timestamp::parse(value).map_err(|error| match error {
        TimestampError::Invalid => format!("{label}: invalid timestamp").into(),
        TimestampError::MissingOffset => {
            format!("{label}: timestamp must include a timezone").into()
        }
        TimestampError::Legacy => SelectionFailure::Legacy("unusual legacy ISO timestamp"),
    })
}

fn names(value: &Value, field: &str) -> ReadResult<Vec<String>> {
    let values = value[field]
        .as_array()
        .and_then(|array| {
            array
                .iter()
                .map(|item| {
                    item.as_str()
                        .filter(|name| !name.is_empty())
                        .map(str::to_owned)
                })
                .collect::<Option<Vec<_>>>()
        })
        .ok_or_else(|| format!("{POLICY}: {field} must be a string array"))?;
    if values.iter().collect::<BTreeSet<_>>().len() != values.len() {
        return Err(format!("{POLICY}: {field} contains duplicates").into());
    }
    Ok(values)
}

fn load_policy(root: &Path) -> ReadResult<PromotionPolicy> {
    let project = policy_json(root, PROJECT)?;
    let repository_id = project["repositoryId"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| format!("{PROJECT}: repositoryId is missing"))?
        .to_owned();
    match fs::symlink_metadata(root.join(POLICY)) {
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(PromotionPolicy {
                repository_id,
                default_projection: ProjectionDefault::Derived,
                required_modes: ["docs", "documentation", "release"]
                    .map(str::to_owned)
                    .to_vec(),
                required_operations: ["documentation.modify", "release.publish"]
                    .map(str::to_owned)
                    .to_vec(),
                preserve_existing_registrations: true,
                effective_from_contract_created_at: None,
            });
        }
        Err(_) => return Err(SelectionFailure::Legacy("policy filesystem diagnostic")),
        Ok(_) => {}
    }
    let value = policy_json(root, POLICY)?;
    let mut fields = vec![
        "schemaVersion",
        "repositoryId",
        "defaultProjection",
        "requiredModes",
        "requiredOperations",
        "preserveExistingRegistrations",
    ];
    let schema = &value["schemaVersion"];
    let effective_from_contract_created_at = if legacy_sequence(schema, 1) {
        None
    } else if legacy_sequence(schema, 2) {
        fields.push(EFFECTIVE);
        let raw = value[EFFECTIVE]
            .as_str()
            .filter(|text| !text.is_empty())
            .ok_or_else(|| format!("{POLICY}: {EFFECTIVE} must be a timestamp"))?;
        timestamp(raw, &format!("{POLICY}: {EFFECTIVE}"))?;
        Some(raw.to_owned())
    } else {
        return Err(format!("{POLICY}: unsupported schemaVersion").into());
    };
    if !value.as_object().is_some_and(|object| {
        object.len() == fields.len() && fields.iter().all(|field| object.contains_key(*field))
    }) {
        let version = if schema == true {
            "True".to_owned()
        } else {
            schema.to_string()
        };
        return Err(format!("{POLICY}: fields do not match schemaVersion {version}").into());
    }
    if value["repositoryId"] != repository_id {
        return Err(format!("{POLICY}: schema or repository identity mismatch").into());
    }
    let default_projection = match value["defaultProjection"].as_str() {
        Some("derived") => ProjectionDefault::Derived,
        Some("required") => ProjectionDefault::Required,
        _ if value["defaultProjection"].is_array() || value["defaultProjection"].is_object() => {
            return Err(SelectionFailure::Legacy(
                "legacy projection value diagnostic",
            ));
        }
        _ => return Err(format!("{POLICY}: invalid defaultProjection").into()),
    };
    let required_modes = names(&value, "requiredModes")?;
    let required_operations = names(&value, "requiredOperations")?;
    let preserve_existing_registrations = value["preserveExistingRegistrations"]
        .as_bool()
        .ok_or_else(|| format!("{POLICY}: preserveExistingRegistrations must be boolean"))?;

    let capabilities = policy_json(root, CAPABILITIES)?;
    if capabilities["repositoryId"] != repository_id {
        return Err(format!("{CAPABILITIES}: repository identity mismatch").into());
    }
    let mappings = capabilities["operationMappings"]
        .as_object()
        .ok_or_else(|| format!("{CAPABILITIES}: operationMappings is missing"))?;
    for operation in &required_operations {
        if !mappings
            .get(operation)
            .and_then(Value::as_array)
            .is_some_and(|items| {
                !items.is_empty()
                    && items
                        .iter()
                        .all(|item| item.as_str().is_some_and(|name| !name.is_empty()))
            })
        {
            if !operation
                .bytes()
                .all(|byte| (b' '..=b'~').contains(&byte) && !matches!(byte, b'\'' | b'\\'))
            {
                return Err(SelectionFailure::Legacy("required operation diagnostic"));
            }
            return Err(
                format!("{CAPABILITIES}: required operation '{operation}' is unmapped").into(),
            );
        }
    }
    Ok(PromotionPolicy {
        repository_id,
        default_projection,
        required_modes,
        required_operations,
        preserve_existing_registrations,
        effective_from_contract_created_at,
    })
}

pub fn read_promotion_policy(root: &Path) -> Result<PromotionRead<PromotionPolicy>, String> {
    report(load_policy(root))
}

fn stable_version_numbers(value: &Value) -> bool {
    match value {
        Value::Number(number) => !number.is_f64(),
        Value::Array(values) => values.iter().all(stable_version_numbers),
        Value::Object(object) => object.values().all(stable_version_numbers),
        _ => true,
    }
}

fn recovered_predecessor(root: &Path, id: &str, repository_id: &str) -> ReadResult<bool> {
    let prefix = format!(".ai/decisions/{id}.recovery");
    let canonical = format!("{prefix}.json");
    for path in std::iter::once(canonical.clone()).chain(decision_versions(root, id, "recovery")?) {
        let value = match read_promotion_json(root, &path) {
            Ok(value) => value,
            Err(error) if irregular_file(&error) => continue,
            Err(_) => return Err(SelectionFailure::Legacy("legacy recovery JSON diagnostic")),
        };
        if value["decision"].is_array() || value["decision"].is_object() {
            return Err(SelectionFailure::Legacy("legacy recovery decision value"));
        }
        if !recovery_binds_promotion(&value, id, repository_id) {
            continue;
        }
        if path == canonical {
            return Ok(true);
        }
        if !stable_version_numbers(&value) {
            return Err(SelectionFailure::Legacy("legacy numeric recovery digest"));
        }
        if matching_version(&path, &prefix, &value)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn optional_text<'a>(contract: &'a Value, field: &str, id: &str) -> ReadResult<Option<&'a str>> {
    let value = &contract[field];
    if value.is_null() {
        return Ok(None);
    }
    value
        .as_str()
        .map(Some)
        .ok_or_else(|| format!("{id}: Contract {field} must be a string").into())
}

fn documentation_required(
    contract: &Value,
    id: &str,
    policy: &PromotionPolicy,
    registered: bool,
    additional_paths: &[String],
    acceptance_criteria: &[String],
    governance_compatibility: bool,
) -> ReadResult<bool> {
    if matches!(policy.default_projection, ProjectionDefault::Required)
        || optional_text(contract, "mode", id)?
            .is_some_and(|mode| policy.required_modes.iter().any(|name| name == mode))
    {
        return Ok(true);
    }
    let operation = optional_text(contract, "operation", id)?.filter(|value| !value.is_empty());
    let requested =
        optional_text(contract, "requestedOperation", id)?.filter(|value| !value.is_empty());
    if let (Some(left), Some(right)) = (operation, requested)
        && left != right
    {
        return Err(format!("{id}: Contract operation fields conflict").into());
    }
    if operation.or(requested).is_some_and(|operation| {
        policy
            .required_operations
            .iter()
            .any(|name| name == operation)
    }) {
        return Ok(true);
    }
    let scope = &contract["scope"];
    let items = if scope.is_null() {
        Vec::new()
    } else {
        scope
            .as_array()
            .and_then(|items| items.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
            .ok_or_else(|| format!("{id}: Contract scope must be a string array"))?
    };
    if governance_compatibility && items.iter().any(|item| item.is_empty()) {
        return Err(format!("{id}: Contract scope must be a string array").into());
    }
    let pages = ["", ".zh-CN", ".ja"].map(|locale| format!("docs/work-items/{id}{locale}.md"));
    for item in items
        .into_iter()
        .map(str::to_owned)
        .chain(additional_paths.iter().cloned())
    {
        let normalized = item.replace('\\', "/");
        let pattern = ScopePattern::parse(normalized.trim_start_matches(['.', '/']));
        if PARITY_PAGES
            .into_iter()
            .chain(pages.iter().map(String::as_str))
            .any(|path| pattern.matches(path))
        {
            return Ok(true);
        }
    }
    if acceptance_criteria.iter().any(|criterion| {
        let normalized = if governance_compatibility {
            criterion.to_lowercase().replace('ſ', "s")
        } else {
            criterion.to_lowercase()
        };
        normalized.contains("parity ledger") || normalized.contains("parity registration")
    }) {
        return Ok(true);
    }
    Ok(policy.preserve_existing_registrations && registered)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DocumentationProjectionCandidate {
    work_item_id: String,
    contract: Option<Value>,
    additional_paths: Vec<String>,
    acceptance_criteria: Vec<String>,
    has_existing_registration: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GovernanceDocumentationProjectionBatch {
    state: String,
    required: BTreeMap<String, bool>,
    invalid_work_items: Vec<String>,
}

fn required_for_candidate(
    candidate: &DocumentationProjectionCandidate,
    policy: &PromotionPolicy,
    effective: Option<NaiveDateTime>,
) -> ReadResult<bool> {
    let id = &candidate.work_item_id;
    let Some(contract) = candidate.contract.as_ref() else {
        if effective.is_some() {
            return Err(
                format!("{id}: Contract is required by the effective projection policy").into(),
            );
        }
        return Ok(
            matches!(policy.default_projection, ProjectionDefault::Required)
                || candidate.has_existing_registration,
        );
    };
    if let Some(effective) = effective {
        let created_at = contract["createdAt"]
            .as_str()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                format!("{id}: Contract createdAt is required by the effective projection policy")
            })?;
        if timestamp(created_at, &format!("{id}: Contract createdAt"))? < effective {
            return Ok(false);
        }
    }
    documentation_required(
        contract,
        id,
        policy,
        candidate.has_existing_registration,
        &candidate.additional_paths,
        &candidate.acceptance_criteria,
        true,
    )
}

fn fail_closed_projection_batch(
    state: &str,
    candidates: &[DocumentationProjectionCandidate],
) -> GovernanceDocumentationProjectionBatch {
    GovernanceDocumentationProjectionBatch {
        state: state.into(),
        required: candidates
            .iter()
            .map(|candidate| (candidate.work_item_id.clone(), true))
            .collect(),
        invalid_work_items: Vec::new(),
    }
}

pub fn select_governance_documentation_projection(
    root: &Path,
    candidates: &[DocumentationProjectionCandidate],
) -> GovernanceDocumentationProjectionBatch {
    let policy = match load_policy(root) {
        Ok(policy) => policy,
        Err(_) => return fail_closed_projection_batch("invalid", candidates),
    };
    let effective = match policy
        .effective_from_contract_created_at
        .as_deref()
        .map(|raw| timestamp(raw, &format!("{POLICY}: {EFFECTIVE}")))
        .transpose()
    {
        Ok(effective) => effective,
        Err(_) => return fail_closed_projection_batch("invalid", candidates),
    };
    let mut required = BTreeMap::new();
    let mut invalid_work_items = Vec::new();
    for candidate in candidates {
        match required_for_candidate(candidate, &policy, effective) {
            Ok(value) => {
                required.insert(candidate.work_item_id.clone(), value);
            }
            Err(_) => {
                required.insert(candidate.work_item_id.clone(), true);
                invalid_work_items.push(candidate.work_item_id.clone());
            }
        }
    }
    GovernanceDocumentationProjectionBatch {
        state: "checked".into(),
        required,
        invalid_work_items,
    }
}

fn governance_record_json(root: &Path, relative: &str) -> Option<Value> {
    serde_json::from_slice::<Value>(&fs::read(root.join(relative)).ok()?)
        .ok()
        .filter(Value::is_object)
}

fn governance_created_at(root: &Path, work_item_id: &str) -> Option<NaiveDateTime> {
    ["contract", "archive"].into_iter().find_map(|suffix| {
        let relative = format!(".ai/work-items/archive/{work_item_id}.{suffix}.json");
        let value = governance_record_json(root, &relative)?;
        let raw = value.get("createdAt")?.as_str()?;
        timestamp::parse(raw).ok()
    })
}

fn governance_short_id(work_item_id: &str) -> String {
    let upper = work_item_id.to_ascii_uppercase();
    let Some(rest) = upper.strip_prefix("WI-") else {
        return work_item_id.to_owned();
    };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return work_item_id.to_owned();
    }
    let suffix = &rest[digits..];
    let letter = suffix
        .bytes()
        .next()
        .filter(u8::is_ascii_alphabetic)
        .map(|_| 1)
        .unwrap_or_default();
    format!("WI-{}", &rest[..digits + letter])
}

fn governance_locations(root: &Path) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let mut locations = BTreeMap::<String, BTreeSet<String>>::new();
    for location in ["active", "archive"] {
        let directory = root.join(".ai/work-items").join(location);
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                continue;
            }
            Err(error) => return Err(format!("{}: {error}", directory.display())),
        };
        for entry in entries {
            let entry = entry.map_err(|error| format!("{}: {error}", directory.display()))?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Some(work_item_id) = name.strip_suffix(".contract.json") else {
                continue;
            };
            locations
                .entry(work_item_id.to_owned())
                .or_default()
                .insert(location.to_owned());
        }
    }
    Ok(locations)
}

fn governance_policy_state(root: &Path) -> String {
    let project = root.join(PROJECT);
    if fs::symlink_metadata(&project).is_ok() {
        return "checked".to_owned();
    }
    if is_source_only_governance_repository(root) {
        "not_applicable_unattached".to_owned()
    } else {
        "invalid".to_owned()
    }
}

pub fn is_source_only_governance_repository(root: &Path) -> bool {
    let ai = root.join(".ai");
    let metadata = match fs::symlink_metadata(&ai) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return true;
        }
        Err(_) => return false,
    };
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return false;
    }
    let entries = match fs::read_dir(&ai) {
        Ok(entries) => entries,
        Err(_) => return false,
    };
    entries.into_iter().all(|entry| {
        let Ok(entry) = entry else {
            return false;
        };
        if !matches!(
            entry.file_name().to_str(),
            Some("README.md" | "glossary.md")
        ) {
            return false;
        }
        fs::symlink_metadata(entry.path())
            .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink())
    })
}

fn governance_problem_string(value: Option<&Value>, default: &str) -> String {
    match value {
        None => default.to_owned(),
        Some(Value::String(value)) => value.clone(),
        Some(Value::Bool(value)) => (if *value { "True" } else { "False" }).into(),
        Some(Value::Null) => "None".into(),
        Some(value) => value.to_string(),
    }
}

fn governance_problem_names(root: &Path) -> Result<Vec<String>, String> {
    let directory = root.join(".ai/problems");
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(Vec::new());
        }
        Err(error) => {
            return Err(format!("read {}: {error}", directory.display()));
        }
    };
    problem_names(
        &directory,
        entries.map(|entry| entry.map(|entry| entry.file_name())),
    )
}

fn problem_names(
    directory: &Path,
    entries: impl Iterator<Item = std::io::Result<std::ffi::OsString>>,
) -> Result<Vec<String>, String> {
    let mut names = entries
        .map(|entry| entry.map_err(|error| format!("read {} entry: {error}", directory.display())))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter_map(|name| {
            name.to_str()
                .filter(|name| name.ends_with(".json"))
                .map(str::to_owned)
        })
        .collect::<Vec<_>>();
    names.sort();
    Ok(names)
}

fn ordinary_problem_catalog(root: &Path) -> Result<Value, String> {
    let root_dir = Dir::open_ambient_dir(root, ambient_authority())
        .map_err(|error| format!("open governance repository {}: {error}", root.display()))?;
    let ai = open_cap_directory_nofollow_strict(&root_dir, ".ai", &root.join(".ai"))
        .map_err(|error| format!("inspect governance directory: {error}"))?;
    let path = root.join(".ai/problems");
    match ai.symlink_metadata("problems") {
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(governance_problem_catalog(root, Vec::new(), None, false));
        }
        Err(error) => return Err(format!("inspect {}: {error}", path.display())),
        Ok(_) => {}
    }
    let directory = open_cap_directory_nofollow_strict(&ai, "problems", &path)
        .map_err(|error| format!("inspect governance problem catalog: {error}"))?;
    let entries = directory
        .entries()
        .map_err(|error| format!("read {}: {error}", path.display()))?;
    let names = problem_names(
        &path,
        entries.map(|entry| entry.map(|entry| entry.file_name())),
    )?;
    for name in &names {
        let record = path.join(name);
        let metadata = directory
            .symlink_metadata(name)
            .map_err(|error| format!("inspect {}: {error}", record.display()))?;
        if !metadata.is_file() {
            return Err(format!(
                "{}: governance problem record must be a regular file",
                record.display()
            ));
        }
    }
    Ok(governance_problem_catalog(
        root,
        names,
        Some(&directory),
        false,
    ))
}

fn governance_problem_catalog(
    root: &Path,
    names: Vec<String>,
    ordinary_directory: Option<&Dir>,
    preserve_complex_entries: bool,
) -> Value {
    let mut problems = Vec::new();
    let mut findings = Vec::new();
    let mut fallback_entries = Vec::new();
    for name in names {
        let relative = format!(".ai/problems/{name}");
        let path = root.join(&relative);
        let bytes = match ordinary_directory {
            Some(directory) => read_regular_cap_bounded(directory, &name, &path, u64::MAX).ok(),
            None => fs::read(&path).ok(),
        };
        let value = match bytes.and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()) {
            Some(value) if value.is_object() => value,
            _ => {
                findings.push(serde_json::json!({
                    "workItemId": "repository",
                    "code": "unknown_problem",
                    "path": relative
                }));
                continue;
            }
        };
        let Some(object) = value.as_object() else {
            continue;
        };
        if preserve_complex_entries
            && ["id", "state", "workItemId"].into_iter().any(|field| {
                object
                    .get(field)
                    .is_some_and(|field| field.is_array() || field.is_object())
            })
        {
            fallback_entries.push(serde_json::json!({"path": relative, "value": value}));
            continue;
        }
        let id = governance_problem_string(
            object.get("id"),
            Path::new(&name)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or(&name),
        );
        let state = governance_problem_string(object.get("state"), "unknown");
        let work_item_id = governance_problem_string(object.get("workItemId"), "unknown");
        problems.push(serde_json::json!({
            "id": id,
            "state": state,
            "workItemId": work_item_id
        }));
        if state == "unknown" {
            findings.push(serde_json::json!({
                "workItemId": work_item_id,
                "code": "unknown_problem",
                "path": relative
            }));
        }
    }
    serde_json::json!({
        "problems": problems,
        "findings": findings,
        "fallbackEntries": fallback_entries
    })
}

pub fn source_only_governance_ledger_findings(root: &Path) -> Result<Vec<Value>, String> {
    let (rows, missing_pages) = governance_rows(root)?;
    Ok(ledger_findings(&rows, &missing_pages, &BTreeMap::new()))
}

fn ledger_findings(
    rows: &BTreeMap<String, BTreeMap<&'static str, String>>,
    missing_pages: &[&str],
    locations: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<Value> {
    let finding = |work_item: &str, code: &str, path: &str| {
        serde_json::json!({
            "workItemId": work_item,
            "code": code,
            "path": path,
            "severity": "error",
        })
    };
    let mut findings = missing_pages
        .iter()
        .map(|path| finding("repository", "missing_parity_document", path))
        .collect::<Vec<_>>();
    let mut short_ids = BTreeMap::new();
    for short in locations
        .keys()
        .filter_map(|id| governance_short_work_item_id(id))
    {
        *short_ids.entry(short).or_insert(0) += 1;
    }
    for (registered_id, translations) in rows {
        let path = translations
            .keys()
            .next()
            .copied()
            .unwrap_or("docs/reference");
        match short_ids.get(registered_id) {
            Some(count) if *count > 1 => {
                findings.push(finding(registered_id, "ambiguous_short_id", path))
            }
            None if !locations.contains_key(registered_id) => {
                findings.push(finding(registered_id, "missing_work_item", path));
            }
            _ => {}
        }
    }
    for (work_item, item_locations) in locations {
        if item_locations.contains("active") && item_locations.contains("archive") {
            findings.push(finding(work_item, "duplicate_work_item", ".ai/work-items"));
        }
    }
    findings
}

pub fn governance_integrity_inventory(root: &Path, current_release: &str) -> Result<Value, String> {
    governance_inventory(root, current_release, false)
}

pub fn governance_integrity_inventory_with_pending_parity(
    root: &Path,
    current_release: &str,
) -> Result<Value, String> {
    governance_inventory(root, current_release, true)
}

#[derive(Clone, Copy)]
pub enum DirectAttachedGovernanceScope {
    Active,
    ActiveWithProblems,
    Archives,
}

pub fn direct_attached_governance_scope(
    root: &Path,
) -> Result<DirectAttachedGovernanceScope, String> {
    use DirectAttachedGovernanceScope::{Active, Archives};

    if !super::pending_parity::local_observation_supported()
        || std::env::var_os("GITHUB_ACTIONS").is_some_and(|value| value == "true")
    {
        return Err(
            "governance checkout has hosted event metadata without a validated hosted route".into(),
        );
    }
    if ordinary_attached_report::local_attached_project(root).is_none() {
        return Err(format!(
            "attached governance requires a readable repository identity in {PROJECT}"
        ));
    }
    let locations = governance_locations(root)?;
    if locations.values().any(|places| places.contains("archive")) {
        return Ok(Archives);
    }
    if governance_problem_names(root)?.is_empty() {
        Ok(Active)
    } else {
        Ok(DirectAttachedGovernanceScope::ActiveWithProblems)
    }
}

pub fn ordinary_local_active_governance_inventory(
    root: &Path,
) -> Result<PromotionRead<Value>, String> {
    collect_governance_inventory(root, "", InventoryMode::DirectActiveProblems)
}

pub fn ordinary_archived_governance_inventory(
    root: &Path,
    current_release: &str,
) -> Result<PromotionRead<Value>, String> {
    collect_governance_inventory(root, current_release, InventoryMode::DirectArchives)
}

#[doc(hidden)]
pub fn hosted_ordinary_archived_governance_inventory(
    root: &Path,
    current_release: &str,
    route: &GatePlan,
    release: Option<&ReleaseRequest>,
    verified_active_receipt: Option<&str>,
) -> Result<PromotionRead<Value>, String> {
    cockpit_git::with_read_only_observation(|| {
        let history = match (release, verified_active_receipt) {
            (Some(request), None) => Some(hosted_archive::HostedArchiveHistory::observe_release(
                root, route, request,
            )?),
            (None, receipt) => hosted_archive::HostedArchiveHistory::observe(root, route, receipt)?,
            (Some(_), Some(_)) => {
                return Err(
                    "release governance does not accept active verification evidence".into(),
                );
            }
        };
        let Some(history) = history else {
            return Ok(PromotionRead::Legacy(
                "ordinary hosted archive history is unavailable",
            ));
        };
        let report = collect_governance_inventory(
            root,
            current_release,
            InventoryMode::HostedArchives(&history),
        )?;
        history.require_current(root)?;
        Ok(report)
    })
}

#[derive(Clone, Copy)]
enum InventoryMode<'a> {
    Base,
    WithPendingParity,
    DirectActiveProblems,
    DirectArchives,
    HostedArchives(&'a hosted_archive::HostedArchiveHistory),
}

fn governance_inventory(
    root: &Path,
    current_release: &str,
    include_pending_parity: bool,
) -> Result<Value, String> {
    let mode = if include_pending_parity {
        InventoryMode::WithPendingParity
    } else {
        InventoryMode::Base
    };
    match collect_governance_inventory(root, current_release, mode)? {
        PromotionRead::Native(inventory) => Ok(inventory),
        PromotionRead::Legacy(reason) => Err(reason.to_owned()),
    }
}

fn collect_governance_inventory(
    root: &Path,
    current_release: &str,
    mode: InventoryMode<'_>,
) -> Result<PromotionRead<Value>, String> {
    let physical_root =
        std::fs::canonicalize(root).map_err(|error| format!("{}: {error}", root.display()))?;
    let root = physical_root.as_path();
    let include_pending_parity = !matches!(mode, InventoryMode::Base);
    let hosted_archive = match mode {
        InventoryMode::HostedArchives(history) => Some(history),
        _ => None,
    };
    let direct_active_problems = matches!(mode, InventoryMode::DirectActiveProblems);
    let direct_archives = matches!(
        mode,
        InventoryMode::DirectArchives | InventoryMode::HostedArchives(_)
    );
    let direct_archive_catalog = matches!(mode, InventoryMode::DirectArchives);
    let direct_problem_catalog = if direct_active_problems || direct_archive_catalog {
        Some(ordinary_problem_catalog(root)?)
    } else {
        None
    };
    let (rows, missing_parity_pages) = governance_rows(root)?;
    let status_by_line = rows
        .values()
        .flat_map(BTreeMap::values)
        .map(|line| {
            (
                line.clone(),
                governance_status_cell(line).map(str::to_owned),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let locations = governance_locations(root)?;
    if direct_active_problems
        && locations
            .values()
            .any(|places| places.len() != 1 || !places.contains("active"))
    {
        return Ok(PromotionRead::Legacy(
            "problem catalog requires ordinary active governance",
        ));
    }
    let hosted_active_only = hosted_archive.is_some_and(|history| !history.is_release())
        && locations
            .values()
            .all(|places| places.len() == 1 && places.contains("active"));
    let ledger_findings = ledger_findings(&rows, &missing_parity_pages, &locations);
    let release_tokens = [
        format!("v{current_release}").to_ascii_lowercase(),
        format!("v{}", current_release.replace('.', "-")).to_ascii_lowercase(),
    ];
    let in_release_name = |work_item_id: &str| {
        let work_item_id = work_item_id.to_ascii_lowercase();
        release_tokens
            .iter()
            .any(|token| work_item_id.contains(token))
    };
    let cycle_start = locations
        .iter()
        .filter(|(work_item_id, item_locations)| {
            item_locations.contains("archive") && in_release_name(work_item_id)
        })
        .filter_map(|(work_item_id, _)| governance_created_at(root, work_item_id))
        .min();
    let mut classifications = BTreeMap::<String, String>::new();
    for (work_item_id, item_locations) in &locations {
        let location = if item_locations.contains("active") {
            "active"
        } else {
            "archive"
        };
        let classification = if location == "active" {
            "current_active"
        } else if in_release_name(work_item_id) {
            "current_release_cycle"
        } else {
            match (cycle_start, governance_created_at(root, work_item_id)) {
                (Some(start), Some(created_at)) if created_at >= start => "current_release_cycle",
                (_, None) => "legacy",
                _ => "historical",
            }
        };
        classifications.insert(work_item_id.clone(), classification.to_owned());
    }
    let unconfirmed_history = if include_pending_parity {
        let release_cutoff_missing = cycle_start.is_none()
            && locations
                .iter()
                .filter(|(id, places)| places.contains("archive") && in_release_name(id))
                .all(|(id, _)| ordinary_attached_report::archive_has_no_recorded_date(root, id));
        ordinary_attached_report::unconfirmed_historical_archives(
            root,
            hosted_archive,
            &locations,
            &classifications,
            release_cutoff_missing,
        )
    } else {
        BTreeSet::new()
    };
    let mut inventory = Vec::new();
    let mut candidates = Vec::new();
    for (work_item_id, item_locations) in &locations {
        let location = if item_locations.contains("active") {
            "active"
        } else {
            "archive"
        };
        let classification = &classifications[work_item_id];
        let mut record = serde_json::json!({
            "classification": classification,
            "location": location,
            "workItemId": work_item_id,
        });
        if matches!(classification.as_str(), "historical" | "legacy") {
            if unconfirmed_history.contains(work_item_id) {
                record["lifecycleState"] = serde_json::json!("unknown");
            } else {
                record["exemption"] = serde_json::json!(if classification == "legacy" {
                    "missing_created_at"
                } else {
                    "before_current_release_cycle"
                });
            }
            inventory.push(record);
            continue;
        }
        let relative_contract = format!(".ai/work-items/{location}/{work_item_id}.contract.json");
        let contract = governance_record_json(root, &relative_contract);
        let (additional_paths, acceptance_criteria) = if location == "active" {
            let summary = governance_record_json(
                root,
                &format!(".ai/work-items/active/{work_item_id}.summary.json"),
            );
            let changed_paths = summary
                .as_ref()
                .and_then(|value| value.get("changedPaths"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            let acceptance = contract
                .as_ref()
                .and_then(|value| value.get("acceptanceCriteria"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            (changed_paths, acceptance)
        } else {
            (Vec::new(), Vec::new())
        };
        let work_item_rows = rows
            .get(work_item_id)
            .or_else(|| rows.get(&governance_short_id(work_item_id)));
        candidates.push(DocumentationProjectionCandidate {
            work_item_id: work_item_id.clone(),
            contract,
            additional_paths,
            acceptance_criteria,
            has_existing_registration: work_item_rows
                .is_some_and(|translations| !translations.is_empty()),
        });
        inventory.push(record);
    }
    let documentation_policy_state = governance_policy_state(root);
    let projection = if documentation_policy_state == "checked" {
        Some(select_governance_documentation_projection(
            root,
            &candidates,
        ))
    } else {
        None
    };
    let required = projection
        .as_ref()
        .map(|selection| selection.required.clone())
        .unwrap_or_default();
    let invalid_work_items = projection
        .as_ref()
        .map(|selection| selection.invalid_work_items.clone())
        .unwrap_or_default();
    let documentation_policy_state = projection
        .as_ref()
        .map(|selection| selection.state.clone())
        .unwrap_or(documentation_policy_state);
    let problem_catalog = match direct_problem_catalog {
        Some(catalog) => catalog,
        None if hosted_archive.is_some() => ordinary_problem_catalog(root)?,
        None => governance_problem_catalog(
            root,
            governance_problem_names(root)?,
            None,
            matches!(mode, InventoryMode::Base),
        ),
    };
    let current_cycle_start = cycle_start.map(|value| {
        let mut formatted = value.format("%Y-%m-%dT%H:%M:%S").to_string();
        let micros = value.and_utc().timestamp_subsec_micros();
        if micros != 0 {
            formatted.push_str(&format!(".{micros:06}"));
        }
        formatted.push('Z');
        formatted
    });
    let blocking_ledger_identity = || {
        ledger_findings
            .iter()
            .filter(|finding| match finding["code"].as_str() {
                Some("missing_work_item" | "duplicate_work_item") => true,
                Some("ambiguous_short_id") => {
                    let Some(short_id) = finding["workItemId"].as_str() else {
                        return false;
                    };
                    let mut members = classifications.iter().filter(|(id, _)| {
                        governance_short_work_item_id(id).as_deref() == Some(short_id)
                    });
                    members.clone().any(|(_, classification)| {
                        matches!(
                            classification.as_str(),
                            "current_active" | "current_release_cycle"
                        )
                    }) && !members.clone().all(|(id, _)| rows.contains_key(id))
                        && members.all(|(id, _)| {
                            let archived = locations[id].contains("archive");
                            crate::historical_compatibility::recovery_decision_candidate_paths(
                                root, id, archived,
                            )
                            .is_ok_and(|(paths, _)| paths.is_empty())
                        })
                }
                _ => false,
            })
    };
    let archive_compatibility = |reason| {
        let unverifiable_recoveries = if direct_archives && hosted_archive.is_none() {
            ordinary_attached_report::unverifiable_local_recovery_findings(root, &locations)
        } else {
            BTreeMap::new()
        };
        let rejected_parity = if direct_archives && hosted_archive.is_none() {
            ordinary_attached_report::rejected_recovered_parity_findings(
                root,
                &locations,
                &classifications,
                &rows,
            )
        } else {
            BTreeMap::new()
        };
        let archive_policy_invalid = direct_archives && documentation_policy_state == "invalid";
        let mut findings = if unconfirmed_history.is_empty() {
            let blocking: Vec<_> = blocking_ledger_identity().cloned().collect();
            if blocking.is_empty()
                && unverifiable_recoveries.is_empty()
                && rejected_parity.is_empty()
                && !archive_policy_invalid
            {
                return PromotionRead::Legacy(reason);
            }
            blocking
        } else {
            ledger_findings.clone()
        };
        if archive_policy_invalid {
            findings.push(serde_json::json!({
                "workItemId": "repository",
                "code": "invalid_documentation_policy",
                "path": POLICY,
                "severity": "error",
            }));
        }
        findings.extend(
            unconfirmed_history
                .iter()
                .map(|id| ordinary_attached_report::unconfirmed_historical_archive_finding(id)),
        );
        findings.extend(unverifiable_recoveries.values().cloned());
        findings.extend(rejected_parity.values().flatten().cloned());
        findings.push(serde_json::json!({
            "workItemId": "repository",
            "code": "governance_checks_incomplete",
            "path": ".ai",
            "severity": "error",
            "message": format!("Additional governance checks could not be completed: {reason}."),
        }));
        let inventory = inventory
            .iter()
            .filter_map(|record| {
                let id = record["workItemId"].as_str()?;
                if unverifiable_recoveries.contains_key(id) {
                    let mut record = record.clone();
                    record["lifecycleState"] = serde_json::json!("closure_invalid");
                    Some(record)
                } else if rejected_parity.contains_key(id) {
                    let mut record = record.clone();
                    record["lifecycleState"] = serde_json::json!("unknown");
                    Some(record)
                } else {
                    unconfirmed_history.contains(id).then(|| record.clone())
                }
            })
            .collect::<Vec<_>>();
        PromotionRead::Native(serde_json::json!({
            "currentCycleStart": current_cycle_start,
            "documentationPolicyState": documentation_policy_state,
            "ordinaryAttachedReport": {"findings": findings, "inventory": inventory, "problems": []},
        }))
    };
    let ordinary = include_pending_parity
        .then(|| {
            ordinary_attached_report::prepare(
                ordinary_attached_report::ArchiveObservation {
                    root,
                    hosted: hosted_archive,
                    local_cycle_start: cycle_start.filter(|start| {
                        matches!(mode, InventoryMode::DirectArchives)
                            && locations.iter().any(|(id, places)| {
                                places.len() == 1
                                    && places.contains("archive")
                                    && in_release_name(id)
                                    && ordinary_attached_report::ordinary_archive_contract_created_at(
                                        root, id,
                                    ) == Some(*start)
                            })
                    }),
                    unconfirmed_history: &unconfirmed_history,
                },
                &documentation_policy_state,
                &locations,
                &classifications,
                &rows,
                &required,
            )
        })
        .flatten();
    if direct_active_problems && ordinary.is_none() {
        return Ok(PromotionRead::Legacy(
            "problem catalog or active governance requires compatibility",
        ));
    }
    if direct_archives
        && let Some(error) = classifications.iter().find_map(|(id, classification)| {
            (classification == "current_release_cycle")
                .then(|| ordinary_attached_report::archive_events_error(root, id))
                .flatten()
        })
    {
        return Err(error);
    }
    if direct_archives
        && !ordinary
            .as_ref()
            .is_some_and(|report| hosted_active_only || report.has_archives())
    {
        return Ok(archive_compatibility(
            "ordinary archive evidence is unavailable",
        ));
    }
    let pending = include_pending_parity.then(|| {
        super::pending_parity::governance(
            root,
            |id| {
                let archived = locations
                    .get(id)
                    .is_some_and(|locations| locations.len() == 1 && locations.contains("archive"))
                    && classifications
                        .get(id)
                        .is_some_and(|classification| classification == "current_release_cycle");
                archived.then(|| {
                    rows.contains_key(id)
                        || governance_short_work_item_id(id)
                            .is_some_and(|short| rows.contains_key(&short))
                })
            },
            ordinary.as_ref().map(|ordinary| &ordinary.pending_archives),
            hosted_archive.and_then(hosted_archive::HostedArchiveHistory::pending_review),
        )
    });
    if direct_archives
        && let Some((ordinary, pending)) = ordinary.as_ref().zip(pending.as_ref())
        && !ordinary.pending_archives_are_classified(pending)
    {
        return Ok(archive_compatibility(
            "pending archive finalization evidence is unavailable",
        ));
    }
    let mut work_item_document_issues = BTreeMap::new();
    let mut work_item_record_findings = unconfirmed_history
        .iter()
        .map(|id| ordinary_attached_report::unconfirmed_historical_archive_finding(id))
        .collect::<Vec<_>>();
    let mut active_parity = BTreeMap::new();
    let mut archive_digest_findings = BTreeMap::new();
    for candidate in &candidates {
        let location = if locations
            .get(&candidate.work_item_id)
            .is_some_and(|item_locations| item_locations.contains("active"))
        {
            "active"
        } else {
            "archive"
        };
        let projection_required = required
            .get(&candidate.work_item_id)
            .copied()
            .unwrap_or(true);
        if location == "active" {
            let work_item_id = &candidate.work_item_id;
            let parity_rows = rows.get(work_item_id).or_else(|| {
                governance_short_work_item_id(work_item_id).and_then(|short_id| rows.get(&short_id))
            });
            active_parity.insert(
                work_item_id,
                active_parity::evaluate(work_item_id, projection_required, parity_rows),
            );
        } else {
            let work_item_id = &candidate.work_item_id;
            let finding = match archive_digests::check(root, work_item_id) {
                archive_digests::Check::Matches => Some(Value::Null),
                archive_digests::Check::Mismatch => Some(serde_json::json!({
                    "workItemId": work_item_id,
                    "code": "archive_digest_mismatch",
                    "path": format!(".ai/work-items/archive/{work_item_id}.archive.json"),
                    "severity": "error"
                })),
                archive_digests::Check::Unreadable { record, reason } if direct_archives => {
                    Some(serde_json::json!({
                        "workItemId": work_item_id,
                        "code": "archive_digest_record_unreadable",
                        "path": format!(".ai/work-items/archive/{work_item_id}.{record}.json"),
                        "message": reason,
                        "severity": "error"
                    }))
                }
                archive_digests::Check::Unreadable { .. } => None,
            };
            if let Some(finding) = finding {
                archive_digest_findings.insert(work_item_id, finding);
            }
        }
        let required_suffixes: &[&str] = if location == "active" {
            &["contract", "summary"]
        } else {
            &["contract", "summary", "archive", "outcome"]
        };
        work_item_record_findings.extend(required_suffixes.iter().filter_map(|suffix| {
            let relative = format!(
                ".ai/work-items/{location}/{}.{}.json",
                candidate.work_item_id, suffix
            );
            (!root.join(&relative).is_file()).then(|| {
                serde_json::json!({
                    "workItemId": candidate.work_item_id,
                    "code": format!("missing_{suffix}"),
                    "path": relative,
                    "severity": "error"
                })
            })
        }));
        if projection_required {
            let issues = super::documentation_status::governance_work_item_document_issues(
                root,
                &candidate.work_item_id,
            );
            if !issues.is_empty() {
                work_item_document_issues.insert(candidate.work_item_id.clone(), issues);
            }
        }
    }
    let mut projection = serde_json::json!({
        "rows": rows,
        "missingParityPages": missing_parity_pages,
        "ledgerFindings": ledger_findings,
        "statusByLine": status_by_line,
        "locations": locations,
        "classifications": classifications,
        "currentCycleStart": current_cycle_start,
        "documentationPolicyState": documentation_policy_state,
        "projectionRequiredByWorkItem": required,
        "invalidProjectionWorkItems": invalid_work_items,
        "workItemDocumentIssues": work_item_document_issues,
        "workItemRecordFindings": work_item_record_findings,
        "activeParity": active_parity,
        "archiveDigestFindings": archive_digest_findings,
        "problemCatalog": problem_catalog,
        "inventory": inventory,
    });
    if let Some(pending) = pending {
        projection["pendingParity"] = pending;
    }
    if let Some(ordinary) = ordinary
        && let Some(report) = ordinary.finish(&projection)
    {
        projection["ordinaryAttachedReport"] = report;
    }
    if direct_archives && !projection["ordinaryAttachedReport"].is_object() {
        let incomplete =
            archive_compatibility("the ordinary archive report could not be completed");
        if matches!(incomplete, PromotionRead::Native(_)) {
            return Ok(incomplete);
        }
        return Err("proved archives did not produce a complete governance report".into());
    }
    if direct_active_problems && !projection["ordinaryAttachedReport"].is_object() {
        return Err("ordinary problem catalog did not produce a complete governance report".into());
    }
    Ok(PromotionRead::Native(projection))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosedPromotionSelection {
    work_items: Vec<String>,
    excluded_before_policy_effective_at: usize,
}

fn select_closed(root: &Path) -> ReadResult<ClosedPromotionSelection> {
    let candidates = closed_promotion_candidates(root)?;
    let policy = load_policy(root)?;
    let registered = registration_tokens(root)
        .map_err(|_| SelectionFailure::Legacy("parity registration input diagnostic"))?;
    let effective = policy
        .effective_from_contract_created_at
        .as_deref()
        .map(|raw| timestamp(raw, &format!("{POLICY}: {EFFECTIVE}")))
        .transpose()?;
    let mut work_items = Vec::new();
    let mut excluded_before_policy_effective_at = 0;
    for id in candidates {
        if recovered_predecessor(root, &id, &policy.repository_id)? {
            continue;
        }
        let contract_path = format!(".ai/work-items/archive/{id}.contract.json");
        let contract = match selection_json(root, &contract_path, false) {
            Ok(contract) => contract,
            Err(SelectionFailure::Invalid(_)) => {
                work_items.push(id);
                continue;
            }
            Err(error) => return Err(error),
        };
        if let Some(effective) = effective {
            let created_at = contract["createdAt"]
                .as_str()
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    format!(
                        "{id}: Contract createdAt is required by the effective projection policy"
                    )
                })?;
            if timestamp(created_at, &format!("{id}: Contract createdAt"))? < effective {
                excluded_before_policy_effective_at += 1;
                continue;
            }
        }
        let short = id.split('-').nth(1).map(|number| format!("WI-{number}"));
        let has_registration =
            registered.contains(&id) || short.as_ref().is_some_and(|id| registered.contains(id));
        if documentation_required(&contract, &id, &policy, has_registration, &[], &[], false)? {
            work_items.push(id);
        }
    }
    Ok(ClosedPromotionSelection {
        work_items,
        excluded_before_policy_effective_at,
    })
}

pub fn select_closed_promotion(
    root: &Path,
) -> Result<PromotionRead<ClosedPromotionSelection>, String> {
    report(select_closed(root))
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PromotionCheckAllItem {
    changed_paths: Vec<String>,
    mode: String,
    state: String,
    terminal_evidence: PromotionCheckAllEvidence,
    work_item_id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PromotionCheckAllEvidence {
    archive: String,
    close: Option<String>,
    finalization: Option<String>,
    verification: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PromotionCheckAllReport {
    checked: usize,
    excluded_before_policy_effective_at: usize,
    reports: Vec<PromotionCheckAllItem>,
    state: &'static str,
}

pub struct PromotionCheckAllFailure {
    pub message: String,
    pub diagnostic: Option<Box<Value>>,
}

impl PromotionCheckAllFailure {
    fn message(message: String) -> Self {
        Self {
            message,
            diagnostic: None,
        }
    }

    fn terminal(error: PromotionTerminalError) -> Self {
        match serde_json::to_value(error) {
            Ok(value) => Self {
                message: value
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("promotion document check failed")
                    .to_owned(),
                diagnostic: value
                    .get("diagnostic")
                    .filter(|diagnostic| !diagnostic.is_null())
                    .cloned()
                    .map(Box::new),
            },
            Err(error) => Self::message(error.to_string()),
        }
    }
}

pub fn check_all_promotion_documents(root: &Path) -> Result<String, PromotionCheckAllFailure> {
    let selection = select_closed_promotion(root).map_err(PromotionCheckAllFailure::message)?;
    let selection = match selection {
        PromotionRead::Native(selection) => selection,
        PromotionRead::Legacy(reason) => {
            return Err(PromotionCheckAllFailure::message(format!(
                "native closed promotion selection unavailable: {reason}"
            )));
        }
    };
    let mut reports = Vec::with_capacity(selection.work_items.len());
    for work_item_id in selection.work_items {
        let report = check_promotion_documents(root, &work_item_id)
            .map_err(PromotionCheckAllFailure::terminal)?;
        let report = serde_json::from_value(report).map_err(|error| {
            PromotionCheckAllFailure::message(format!(
                "invalid native promotion check report: {error}"
            ))
        })?;
        reports.push(report);
    }
    let report = PromotionCheckAllReport {
        checked: reports.len(),
        excluded_before_policy_effective_at: selection.excluded_before_policy_effective_at,
        reports,
        state: "current",
    };
    serde_json::to_string_pretty(&report)
        .map_err(|error| PromotionCheckAllFailure::message(error.to_string()))
}
