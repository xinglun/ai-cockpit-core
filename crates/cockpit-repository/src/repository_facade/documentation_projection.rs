use super::*;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DocumentationProjectionPolicy {
    pub(crate) schema_version: u32,
    pub(crate) repository_id: String,
    pub(crate) default_projection: String,
    pub(crate) required_modes: Vec<String>,
    pub(crate) required_operations: Vec<String>,
    pub(crate) preserve_existing_registrations: bool,
    #[serde(default)]
    pub(crate) effective_from_contract_created_at: Option<String>,
}

pub(crate) fn documentation_projection_policy(
    root: &Path,
) -> Result<DocumentationProjectionPolicy, ObserverError> {
    let path = root.join(".ai/project/documentation-policy.json");
    let policy = match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            DocumentationProjectionPolicy {
                schema_version: 1,
                repository_id: repository_id(root).to_string(),
                default_projection: "derived".into(),
                required_modes: vec!["docs".into(), "documentation".into(), "release".into()],
                required_operations: vec!["documentation.modify".into(), "release.publish".into()],
                preserve_existing_registrations: true,
                effective_from_contract_created_at: None,
            }
        }
        Err(source) => return Err(ObserverError::Read { path, source }),
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(ObserverError::State {
                path,
                message: "documentation projection policy must be a regular non-symlink file"
                    .into(),
            });
        }
        Ok(_) => {
            let bytes = read_governance_bytes(&path).map_err(|source| ObserverError::Read {
                path: path.clone(),
                source,
            })?;
            serde_json::from_slice::<DocumentationProjectionPolicy>(&bytes).map_err(|error| {
                ObserverError::State {
                    path: path.clone(),
                    message: format!("documentation projection policy is invalid: {error}"),
                }
            })?
        }
    };

    validate_documentation_projection_policy(policy, path, &repository_id(root).to_string())
}

pub(crate) fn validate_documentation_projection_policy(
    policy: DocumentationProjectionPolicy,
    path: PathBuf,
    expected_repository_id: &str,
) -> Result<DocumentationProjectionPolicy, ObserverError> {
    if policy.repository_id != expected_repository_id {
        return Err(ObserverError::State {
            path: path.clone(),
            message: format!(
                "documentation projection policy repository identity mismatch: expected {expected_repository_id}, found {}",
                policy.repository_id
            ),
        });
    }
    if !matches!(policy.schema_version, 1 | 2)
        || (policy.schema_version == 1 && policy.effective_from_contract_created_at.is_some())
        || (policy.schema_version == 2 && policy.effective_from_contract_created_at.is_none())
    {
        return Err(ObserverError::State {
            path: path.clone(),
            message: "documentation projection policy has an unsupported schema or timestamp shape"
                .into(),
        });
    }
    if !matches!(policy.default_projection.as_str(), "derived" | "required") {
        return Err(ObserverError::State {
            path: path.clone(),
            message:
                "documentation projection policy defaultProjection must be derived or required"
                    .into(),
        });
    }
    for (field, values) in [
        ("requiredModes", &policy.required_modes),
        ("requiredOperations", &policy.required_operations),
    ] {
        let mut unique = BTreeSet::new();
        if values
            .iter()
            .any(|value| value.trim().is_empty() || !unique.insert(value))
        {
            return Err(ObserverError::State {
                path: path.clone(),
                message: format!(
                    "documentation projection policy {field} must contain unique non-empty strings"
                ),
            });
        }
    }
    if let Some(effective_from) = &policy.effective_from_contract_created_at
        && DateTime::parse_from_rfc3339(effective_from).is_err()
    {
        return Err(ObserverError::State {
            path,
            message: "documentation projection policy effectiveFromContractCreatedAt must be an RFC 3339 timestamp".into(),
        });
    }
    Ok(policy)
}

pub(crate) fn has_existing_documentation_registration(
    root: &Path,
    work_item_id: &str,
) -> Result<bool, ObserverError> {
    for suffix in PROJECTION_LOCALE_SUFFIXES {
        let page = root.join(projection_page_path(work_item_id, suffix));
        match fs::symlink_metadata(&page) {
            Ok(_) => return Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => return Err(ObserverError::Read { path: page, source }),
        }
        let path = root.join(projection_parity_path(suffix));
        let bytes = match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(source) => {
                return Err(ObserverError::Read {
                    path: path.clone(),
                    source,
                });
            }
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => continue,
            Ok(_) => read_governance_bytes(&path).map_err(|source| ObserverError::Read {
                path: path.clone(),
                source,
            })?,
        };
        let Ok(contents) = String::from_utf8(bytes) else {
            continue;
        };
        if contents
            .lines()
            .any(|line| parity_row_matches_work_item(line, work_item_id))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn documentation_projection_is_required(
    root: &Path,
    contract: &Contract,
    policy: &DocumentationProjectionPolicy,
) -> Result<bool, ObserverError> {
    if let Some(effective_from) = &policy.effective_from_contract_created_at {
        let contract_path = [
            root.join(format!(
                ".ai/work-items/active/{}.contract.json",
                contract.work_item_id
            )),
            root.join(format!(
                ".ai/work-items/archive/{}.contract.json",
                contract.work_item_id
            )),
        ]
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| root.join(".ai/work-items"));
        let created_at = contract.created_at.as_deref().ok_or_else(|| {
            ObserverError::State {
                path: contract_path.clone(),
                message: "Contract createdAt is required by the effective documentation projection policy".into(),
            }
        })?;
        let created_at = DateTime::parse_from_rfc3339(created_at).map_err(|_| {
            ObserverError::State {
                path: contract_path.clone(),
                message: "Contract createdAt must be an RFC 3339 timestamp for the documentation projection policy".into(),
            }
        })?;
        let effective_from =
            DateTime::parse_from_rfc3339(effective_from).map_err(|_| ObserverError::State {
                path: root.join(".ai/project/documentation-policy.json"),
                message:
                    "documentation projection policy effectiveFromContractCreatedAt is invalid"
                        .into(),
            })?;
        if created_at.with_timezone(&Utc) < effective_from.with_timezone(&Utc) {
            return Ok(false);
        }
    }

    let operation = contract
        .operation
        .as_deref()
        .filter(|value| !value.trim().is_empty());
    let requested_operation = contract
        .requested_operation
        .as_deref()
        .filter(|value| !value.trim().is_empty());
    if let (Some(operation), Some(requested_operation)) = (operation, requested_operation)
        && operation != requested_operation
    {
        return Err(ObserverError::State {
            path: root
                .join(".ai/work-items/active")
                .join(format!("{}.contract.json", contract.work_item_id)),
            message: "Contract operation fields conflict".into(),
        });
    }
    let effective_operation = operation.or(requested_operation);

    if policy.default_projection == "required"
        || contract
            .mode
            .as_ref()
            .is_some_and(|mode| policy.required_modes.contains(mode))
        || effective_operation.is_some_and(|operation| {
            policy
                .required_operations
                .iter()
                .any(|required| required == operation)
        })
    {
        return Ok(true);
    }

    if documentation_scope_requires_projection_with_exclusions(
        &contract.scope,
        &contract.out_of_scope,
        &contract.work_item_id,
    ) || contract.acceptance_criteria.iter().any(|criterion| {
        let criterion = criterion.to_ascii_lowercase();
        criterion.contains("parity ledger") || criterion.contains("parity registration")
    }) {
        return Ok(true);
    }

    if policy.preserve_existing_registrations
        && has_existing_documentation_registration(root, &contract.work_item_id)?
    {
        return Ok(true);
    }
    Ok(false)
}

pub(crate) fn scope_requires_documentation_projection(
    scope: &[String],
    projection_paths: &[String],
) -> bool {
    exact_projection_intent_matches(scope, projection_paths, |_| true)
}

fn exact_projection_intent_matches(
    scope: &[String],
    projection_paths: &[String],
    eligible: impl Fn(&str) -> bool,
) -> bool {
    scope.iter().any(|entry| {
        if scope_pattern_is_unsafe(entry) {
            return false;
        }
        let exact_path = normalized_scope_pattern(entry);
        projection_paths.contains(&exact_path) && eligible(&exact_path)
    })
}

pub fn documentation_scope_requires_projection(scope: &[String], work_item_id: &str) -> bool {
    documentation_scope_requires_projection_with_exclusions(scope, &[], work_item_id)
}

fn documentation_scope_requires_projection_with_exclusions(
    scope: &[String],
    exclusions: &[String],
    work_item_id: &str,
) -> bool {
    let projection_paths = PROJECTION_LOCALE_SUFFIXES
        .into_iter()
        .flat_map(|suffix| {
            [
                projection_page_path(work_item_id, suffix),
                projection_parity_path(suffix),
            ]
        })
        .collect::<Vec<_>>();
    if exclusions.is_empty() {
        return scope_requires_documentation_projection(scope, &projection_paths);
    }
    exact_projection_intent_matches(scope, &projection_paths, |path| {
        declared_scope_allows_path(scope, exclusions, path)
    })
}

pub(crate) const PROJECTION_LOCALE_SUFFIXES: [&str; 3] = ["", ".zh-CN", ".ja"];

pub(crate) fn projection_page_path(id: &str, suffix: &str) -> String {
    format!("docs/work-items/{id}{suffix}.md")
}

pub(crate) fn projection_parity_path(suffix: &str) -> String {
    format!("docs/reference/reference-parity{suffix}.md")
}

pub(crate) fn projection_identity_fields(id: &str) -> [(&str, &str); 3] {
    [
        ("workItemId", id),
        ("lastVerifiedBy", id),
        ("status", "in_progress"),
    ]
}

pub(crate) fn documentation_projection_findings(
    root: &Path,
    contract: &Contract,
) -> Result<Vec<String>, ObserverError> {
    let policy = documentation_projection_policy(root)?;
    if !documentation_projection_is_required(root, contract, &policy)? {
        return Ok(Vec::new());
    }
    let defer = documentation_projection_is_deferred_for_first_checkpoint(root, contract)?;
    documentation_projection_findings_for_phase(root, contract, defer)
}

pub(crate) fn documentation_projection_findings_for_phase(
    root: &Path,
    contract: &Contract,
    defer_unstarted_projection: bool,
) -> Result<Vec<String>, ObserverError> {
    let work_item_docs = root.join("docs/work-items");
    let work_item_docs_is_directory = fs::symlink_metadata(&work_item_docs)
        .map(|metadata| metadata.is_dir() && !metadata.file_type().is_symlink())
        .unwrap_or(false);

    let parity_paths =
        PROJECTION_LOCALE_SUFFIXES.map(|suffix| root.join(projection_parity_path(suffix)));

    let mut findings = Vec::new();
    for suffix in PROJECTION_LOCALE_SUFFIXES {
        let path = root.join(projection_page_path(&contract.work_item_id, suffix));
        let relative = repository_relative_path(root, &path);
        if !work_item_docs_is_directory {
            findings.push(format!(
                "documentation_projection_missing:{relative}:parent must be a regular non-symlink directory"
            ));
            continue;
        }
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                findings.push(format!(
                    "documentation_projection_missing:{relative}:must be a regular non-symlink file"
                ));
                continue;
            }
            Err(source) => {
                return Err(ObserverError::Read { path, source });
            }
        };
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            findings.push(format!(
                "documentation_projection_invalid:{relative}:must be a regular non-symlink file"
            ));
            continue;
        }
        if metadata.len() > 1024 * 1024 {
            findings.push(format!(
                "documentation_projection_invalid:{relative}:exceeds the 1 MiB prearchive bound"
            ));
            continue;
        }
        let contents = String::from_utf8(read_governance_bytes(&path).map_err(|source| {
            ObserverError::Read {
                path: path.clone(),
                source,
            }
        })?)
        .map_err(|_| ObserverError::State {
            path: path.clone(),
            message: "prearchive projection must be UTF-8 Markdown".into(),
        })?;
        for (field, expected) in projection_identity_fields(&contract.work_item_id) {
            let values = markdown_frontmatter_values(&contents, field);
            if values.len() != 1 {
                findings.push(format!(
                    "documentation_projection_invalid:{relative}:frontmatter must contain exactly one {field} field"
                ));
            } else if values[0] != expected {
                findings.push(format!(
                    "documentation_projection_invalid:{relative}:frontmatter {field} must equal {expected}"
                ));
            }
        }
        for field in [
            "terminalArchive",
            "terminalVerification",
            "terminalFinalization",
            "terminalDecision",
        ] {
            if !markdown_frontmatter_values(&contents, field).is_empty() {
                findings.push(format!(
                    "documentation_projection_invalid:{relative}:prearchive projection must not contain terminal field {field}"
                ));
            }
        }
    }

    for path in parity_paths {
        let relative = repository_relative_path(root, &path);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                findings.push(format!(
                    "documentation_projection_missing:{relative}:must be a regular non-symlink file"
                ));
                continue;
            }
            Err(source) => {
                return Err(ObserverError::Read { path, source });
            }
        };
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            findings.push(format!(
                "documentation_projection_invalid:{relative}:must be a regular non-symlink file"
            ));
            continue;
        }
        let contents = String::from_utf8(read_governance_bytes(&path).map_err(|source| {
            ObserverError::Read {
                path: path.clone(),
                source,
            }
        })?)
        .map_err(|_| ObserverError::State {
            path: path.clone(),
            message: "parity ledger must be UTF-8 Markdown".into(),
        })?;
        let row_count = contents
            .lines()
            .filter(|line| parity_row_matches_work_item(line, &contract.work_item_id))
            .count();
        if row_count != 1 {
            findings.push(format!(
                "documentation_projection_invalid:{relative}:expected exactly one parity row for {} but found {row_count}",
                contract.work_item_id
            ));
        }
    }
    if defer_unstarted_projection && documentation_projection_is_unstarted(&findings) {
        return Ok(Vec::new());
    }
    Ok(findings)
}

pub(crate) fn documentation_projection_is_deferred_for_first_checkpoint(
    root: &Path,
    contract: &Contract,
) -> Result<bool, ObserverError> {
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{}.summary.json", contract.work_item_id));
    let metadata = match fs::symlink_metadata(&summary_path) {
        Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => metadata,
        Ok(_) => return Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(source) => {
            return Err(ObserverError::Read {
                path: summary_path,
                source,
            });
        }
    };
    if metadata.len() > 1024 * 1024 {
        return Ok(false);
    }
    let summary = read_json(&summary_path)?;
    Ok(
        summary["state"].as_str() == Some(SummaryState::ImplementationActive.as_str())
            && summary["checkpointCount"] == serde_json::json!(0),
    )
}

pub(crate) fn documentation_projection_is_unstarted(findings: &[String]) -> bool {
    if findings.len() != 6 {
        return false;
    }
    let missing_pages = findings
        .iter()
        .filter(|finding| finding.starts_with("documentation_projection_missing:docs/work-items/"))
        .count();
    let unregistered_parity_rows = findings
        .iter()
        .filter(|finding| {
            finding.contains("docs/reference/reference-parity")
                && (finding.starts_with("documentation_projection_missing:")
                    || finding.contains("expected exactly one parity row for ")
                        && finding.ends_with("found 0"))
        })
        .count();
    missing_pages == 3 && unregistered_parity_rows == 3
}

pub(crate) fn markdown_frontmatter_values<'a>(contents: &'a str, field: &str) -> Vec<&'a str> {
    let mut lines = contents.lines();
    if lines.next().map(str::trim) != Some("---") {
        return Vec::new();
    }
    let prefix = format!("{field}:");
    let mut values = Vec::new();
    for line in lines {
        let line = line.trim();
        if line == "---" {
            break;
        }
        if let Some(value) = line.strip_prefix(&prefix) {
            values.push(value.trim());
        }
    }
    values
}

pub(crate) fn parity_row_matches_work_item(line: &str, work_item_id: &str) -> bool {
    let mut cells = line.trim().split('|');
    let Some(first) = cells.next() else {
        return false;
    };
    let Some(first_cell) = cells.next().map(str::trim) else {
        return false;
    };
    let _ = first;
    first_cell == work_item_id
        || first_cell.starts_with(&format!("{work_item_id} "))
        || first_cell.starts_with(&format!("{work_item_id} —"))
        || first_cell.starts_with(&format!("{work_item_id}——"))
}

pub(crate) fn is_regular_non_symlink(path: &Path) -> Result<bool, ObserverError> {
    let metadata = fs::symlink_metadata(path).map_err(|source| {
        if source.kind() == std::io::ErrorKind::NotFound {
            ObserverError::State {
                path: path.into(),
                message: "path does not exist".into(),
            }
        } else {
            ObserverError::Read {
                path: path.into(),
                source,
            }
        }
    })?;
    Ok(metadata.file_type().is_file())
}

pub(crate) fn optional_regular_artifact(path: &Path, label: &str) -> Result<bool, ObserverError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(ObserverError::State {
            path: path.into(),
            message: format!("{label} must be a regular non-symlink file"),
        }),
        Ok(metadata) if !metadata.is_file() => Err(ObserverError::State {
            path: path.into(),
            message: format!("{label} must be a regular non-symlink file"),
        }),
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(ObserverError::Read {
            path: path.into(),
            source,
        }),
    }
}

#[cfg(test)]
mod scope_intent_tests {
    use super::*;

    #[test]
    fn exact_projection_intent_respects_exclusions_without_affecting_other_items() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let policy = documentation_projection_policy(root).unwrap();
        let mut item: Contract = serde_json::from_value(serde_json::json!({
            "protocolVersion":1,
            "repositoryId":"fixture",
            "workItemId":"WI-990-document-scope",
            "intent":"link documentation only to admitted scope",
            "goal":"keep excluded writes out of the workflow",
            "scope":["docs/reference/**","docs/reference/reference-parity.ja.md"],
            "outOfScope":[],
            "risk":"normal",
            "authority":"authorized",
            "acceptanceCriteria":[],
            "requiredEvidenceClasses":["verification"],
            "verification":["cargo fmt --all -- --check"],
            "baseRevision":"1111111111111111111111111111111111111111",
            "projectProfileDigest":format!("sha256:{}", "1".repeat(64)),
            "repositorySnapshotDigest":format!("sha256:{}", "2".repeat(64)),
        }))
        .unwrap();
        let mut unrelated = item.clone();
        unrelated.work_item_id = "WI-991-independent".into();
        unrelated.scope = vec!["src/**".into()];
        assert!(!documentation_projection_is_required(root, &unrelated, &policy).unwrap());
        assert!(documentation_projection_is_required(root, &item, &policy).unwrap());

        for exclusion in [
            "docs/reference/reference-parity.ja.md",
            "docs/reference/reference-parity*",
            "docs/reference/**",
        ] {
            item.out_of_scope = vec![exclusion.into()];
            assert!(
                !documentation_projection_is_required(root, &item, &policy).unwrap(),
                "{exclusion}"
            );
        }
        assert!(!documentation_projection_is_required(root, &unrelated, &policy).unwrap());

        item.out_of_scope = vec!["docs/reference/another-page.md".into()];
        assert!(documentation_projection_is_required(root, &item, &policy).unwrap());
        item.scope.pop();
        assert!(!documentation_projection_is_required(root, &item, &policy).unwrap());

        item.operation = Some("documentation.modify".into());
        assert!(documentation_projection_is_required(root, &item, &policy).unwrap());
        item.operation = None;
        std::fs::create_dir_all(root.join("docs/work-items")).unwrap();
        std::fs::write(
            root.join(projection_page_path(&item.work_item_id, "")),
            "existing registration fixture",
        )
        .unwrap();
        assert!(documentation_projection_is_required(root, &item, &policy).unwrap());
        assert!(!documentation_projection_is_required(root, &unrelated, &policy).unwrap());
    }
}
