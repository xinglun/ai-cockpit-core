use super::superseded_review::{ReviewPlanReason, superseded_review_plan};
use super::{
    Contract, EvidenceState, ObserverError, PROJECTION_LOCALE_SUFFIXES, RepositorySnapshot,
    RuntimeContext, declared_scope_allows_path, documentation_projection_findings_for_phase,
    documentation_projection_is_required, documentation_projection_policy,
    is_verification_evidence_class, projection_identity_fields, projection_page_path,
    projection_parity_path, read_contract, read_governance_bytes, validate_work_item_id,
    verification_evidence_state,
};
use cockpit_git::GitRepository;
use cockpit_verification::documentation_reader::{
    DOCUMENTATION_FRONTMATTER_KEYS, work_item_frontmatter_findings,
};
use cockpit_verification::gate_plan::{PrePushRegression, load_manifest};
use cockpit_verification::historical_parity::HistoricalParityPolicy;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionChecklist {
    schema_version: u32,
    documentation: DocumentationApplicability,
    documents: Vec<ChecklistDocument>,
    evidence: Vec<ChecklistEvidence>,
    verification_commands: Vec<cockpit_protocol::VerificationDeclaration>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    superseded_review_closeout: Option<ChecklistReviewCloseout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    public_help_preparation: Option<ChecklistPublicHelp>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pre_push_checks: Vec<ChecklistPrePushRegression>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChecklistPrePushRegression {
    id: String,
    reason: String,
    impact_inputs: Vec<String>,
    command: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct PrePushRegressionPlan {
    pub checks: Vec<PrePushRegression>,
    source_binding: Option<(Option<String>, cockpit_core::Digest)>,
}

fn preparation_registry(root: &Path) -> Result<&'static [PrePushRegression], ObserverError> {
    const RELATIVE: &str = "tests/ci/repository_gate_manifest.json";
    static CHECKS: std::sync::OnceLock<Result<Vec<PrePushRegression>, String>> =
        std::sync::OnceLock::new();
    let path = root.join(RELATIVE);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => {
            return Err(ObserverError::State {
                path,
                message: "pre-push regression registry must be a regular file".into(),
            });
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(&[]),
        Err(source) => return Err(ObserverError::Read { path, source }),
    }
    CHECKS
        .get_or_init(|| {
            load_manifest(include_bytes!(
                "../../../tests/ci/repository_gate_manifest.json"
            ))
            .map(|manifest| manifest.pre_push_regressions)
            .map_err(|error| error.to_string())
        })
        .as_deref()
        .map_err(|message| ObserverError::State {
            path,
            message: message.clone(),
        })
}

fn relevant_regressions<'a>(
    checks: &'a [PrePushRegression],
    paths: &[String],
) -> impl Iterator<Item = &'a PrePushRegression> {
    checks.iter().filter(move |check| {
        check.impact_inputs.iter().any(|input| {
            paths.iter().any(|path| {
                super::scope_pattern_relation_for_recovery(path, input)
                    != super::ScopeRelation::Disjoint
            })
        })
    })
}

pub fn pre_push_regression_plan(
    root: &Path,
    id: &str,
) -> Result<PrePushRegressionPlan, ObserverError> {
    let registry = preparation_registry(root)?;
    if registry.is_empty() {
        return Ok(PrePushRegressionPlan {
            checks: Vec::new(),
            source_binding: None,
        });
    }
    validate_work_item_id(id)?;
    let contract = read_contract(&root.join(format!(".ai/work-items/active/{id}.contract.json")))?;
    let snapshot = GitRepository::discover(root)
        .and_then(|repository| repository.snapshot_against(&contract.base_revision))
        .map_err(|error| ObserverError::State {
            path: root.to_owned(),
            message: format!("could not determine pre-push regression impact: {error}"),
        })?;
    let paths = if snapshot.changed_paths.is_empty() {
        &contract.scope
    } else {
        &snapshot.changed_paths
    };
    Ok(PrePushRegressionPlan {
        checks: relevant_regressions(registry, paths).cloned().collect(),
        source_binding: Some((snapshot.head.clone(), super::snapshot_digest(&snapshot)?)),
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChecklistPublicHelp {
    gate_id: String,
    command_references: Vec<String>,
    command: Vec<String>,
}

fn planned_public_help_check(root: &Path, scope: &[String]) -> Option<ChecklistPublicHelp> {
    const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";
    const GATE_ID: &str = "ci_public_help";
    static GATE: std::sync::OnceLock<Option<cockpit_verification::gate_plan::GateDefinition>> =
        std::sync::OnceLock::new();
    if !fs::symlink_metadata(root.join(MANIFEST)).ok()?.is_file() {
        return None;
    }
    let gate = GATE
        .get_or_init(|| {
            let manifest = cockpit_verification::gate_plan::load_manifest(include_bytes!(
                "../../../tests/ci/repository_gate_manifest.json"
            ))
            .ok()?;
            manifest.gates.into_iter().find(|gate| gate.id == GATE_ID)
        })
        .as_ref()?;
    let inputs = gate.impact_inputs.as_ref()?;
    let touches_help = scope.iter().any(|pattern| {
        inputs.iter().any(|input| {
            super::scope_pattern_relation_for_recovery(pattern, input)
                != super::ScopeRelation::Disjoint
        })
    });
    touches_help.then(|| ChecklistPublicHelp {
        gate_id: gate.id.clone(),
        command_references: inputs
            .iter()
            .filter(|path| path.ends_with(".md"))
            .cloned()
            .collect(),
        command: gate.command.clone(),
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChecklistReviewCloseout {
    predecessor_work_item_id: String,
    reason: ReviewPlanReason,
    #[serde(skip_serializing_if = "Option::is_none")]
    old_review_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    replacement_review_url: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DocumentationApplicability {
    Required,
    NotApplicable,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChecklistDocument {
    path: String,
    kind: DocumentKind,
    status: DocumentStatus,
    required_frontmatter: BTreeMap<String, Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    page_template: Option<String>,
    findings: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    clean_parity_template: Option<CleanParityTemplate>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CleanParityTemplate {
    table_header: String,
    pending_row: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DocumentKind {
    WorkItemPage,
    ParityRegistration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DocumentStatus {
    NeedsPreparation,
    NoPreparationIssueFound,
    OutsideDeclaredScope,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChecklistEvidence {
    kind: EvidenceKind,
    stage: EvidenceStage,
    path_or_class: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<VerificationReceiptStatus>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum VerificationReceiptStatus {
    PendingGeneration,
    Ready,
    Stale,
    Contradictory,
    Unknown,
}

impl From<EvidenceState> for VerificationReceiptStatus {
    fn from(state: EvidenceState) -> Self {
        match state {
            EvidenceState::Missing => Self::PendingGeneration,
            EvidenceState::Complete => Self::Ready,
            EvidenceState::Stale => Self::Stale,
            EvidenceState::Contradictory => Self::Contradictory,
            EvidenceState::Unknown => Self::Unknown,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum EvidenceKind {
    RequiredEvidenceClass,
    RuntimeRecord,
    ProviderRecord,
    HumanDecision,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum EvidenceStage {
    BeforeReview,
    BeforeFinish,
    AfterArchive,
    BeforeClose,
}

impl ExecutionChecklist {
    fn unavailable() -> Self {
        Self {
            schema_version: 1,
            documentation: DocumentationApplicability::Unavailable,
            documents: vec![],
            evidence: vec![],
            verification_commands: vec![],
            superseded_review_closeout: None,
            public_help_preparation: None,
            pre_push_checks: Vec::new(),
        }
    }
}

pub(super) fn read_execution_checklist(root: &Path, contract: &Path) -> ExecutionChecklist {
    read_contract(contract)
        .map(|contract| execution_checklist(root, &contract))
        .unwrap_or_else(|_| ExecutionChecklist::unavailable())
}

pub(super) fn observed_execution_checklist(
    root: &Path,
    contract: &Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
) -> ExecutionChecklist {
    let mut checklist = execution_checklist(root, contract);
    if checklist
        .evidence
        .iter()
        .any(|entry| entry.status.is_some())
    {
        let state = verification_evidence_state(root, contract, snapshot, false, current_runtime)
            .unwrap_or(EvidenceState::Unknown)
            .into();
        for entry in &mut checklist.evidence {
            if entry.status.is_some() {
                entry.status = Some(state);
            }
        }
    }
    checklist
}

pub(super) fn execution_checklist(root: &Path, contract: &Contract) -> ExecutionChecklist {
    let mut checklist = ExecutionChecklist::unavailable();
    checklist.public_help_preparation = planned_public_help_check(root, &contract.scope);
    if let Ok(registry) = preparation_registry(root) {
        checklist.pre_push_checks = relevant_regressions(registry, &contract.scope)
            .map(|check| ChecklistPrePushRegression {
                id: check.id.clone(),
                reason: check.reason.clone(),
                impact_inputs: check.impact_inputs.clone(),
                command: std::iter::once("cargo".into())
                    .chain(check.arguments())
                    .collect(),
            })
            .collect();
    }
    checklist.superseded_review_closeout =
        contract
            .predecessor_work_item_id
            .as_deref()
            .map(|predecessor| {
                let mut item = ChecklistReviewCloseout {
                    predecessor_work_item_id: predecessor.into(),
                    reason: ReviewPlanReason::ReplacementObservationUnavailable,
                    old_review_url: None,
                    replacement_review_url: None,
                };
                if let Ok(plan) = superseded_review_plan(root, predecessor) {
                    match plan.successor_work_item_id() {
                        Some(successor) if successor != contract.work_item_id => {
                            item.reason = ReviewPlanReason::ReplacementRecordInvalid;
                        }
                        _ => {
                            item.reason = plan.reason();
                            if let Some((old, new)) = plan.targets() {
                                item.old_review_url = Some(old.url().into());
                                item.replacement_review_url = Some(new.url().into());
                            }
                        }
                    }
                }
                item
            });
    checklist
        .verification_commands
        .clone_from(&contract.verification);
    checklist.evidence = contract
        .required_evidence_classes
        .iter()
        .map(|class| ChecklistEvidence {
            kind: EvidenceKind::RequiredEvidenceClass,
            stage: EvidenceStage::BeforeFinish,
            path_or_class: class.clone(),
            status: is_verification_evidence_class(class)
                .then_some(VerificationReceiptStatus::PendingGeneration),
        })
        .collect();
    let Ok((applicability, documents)) = documentation_items(root, contract) else {
        return checklist;
    };
    checklist.documentation = applicability;
    checklist.documents = documents;
    if applicability == DocumentationApplicability::Required {
        let id = &contract.work_item_id;
        let mut local = vec![
            (
                EvidenceKind::RuntimeRecord,
                EvidenceStage::BeforeReview,
                format!(".ai/work-items/active/{id}.contract.json"),
            ),
            (
                EvidenceKind::RuntimeRecord,
                EvidenceStage::BeforeFinish,
                format!(".ai/evidence/{id}.verification.json"),
            ),
            (
                EvidenceKind::RuntimeRecord,
                EvidenceStage::AfterArchive,
                format!(".ai/work-items/archive/{id}.contract.json"),
            ),
            (
                EvidenceKind::HumanDecision,
                EvidenceStage::BeforeClose,
                format!(".ai/decisions/{id}.close.json"),
            ),
        ];
        if contract.resource_context.is_some() {
            local.push((
                EvidenceKind::ProviderRecord,
                EvidenceStage::BeforeClose,
                format!(".ai/decisions/{id}.finalize.json"),
            ));
        }
        checklist
            .evidence
            .extend(local.into_iter().map(|(kind, stage, path_or_class)| {
                ChecklistEvidence {
                    kind,
                    stage,
                    path_or_class,
                    status: (kind == EvidenceKind::RuntimeRecord
                        && stage == EvidenceStage::BeforeFinish)
                        .then_some(VerificationReceiptStatus::PendingGeneration),
                }
            }));
    } else if contract
        .required_evidence_classes
        .iter()
        .any(|class| is_verification_evidence_class(class))
    {
        checklist.evidence.push(ChecklistEvidence {
            kind: EvidenceKind::RuntimeRecord,
            stage: EvidenceStage::BeforeFinish,
            path_or_class: format!(".ai/evidence/{}.verification.json", contract.work_item_id),
            status: Some(VerificationReceiptStatus::PendingGeneration),
        });
    }
    checklist
}

fn documentation_items(
    root: &Path,
    contract: &Contract,
) -> Result<(DocumentationApplicability, Vec<ChecklistDocument>), ObserverError> {
    validate_work_item_id(&contract.work_item_id)?;
    for dir in ["docs", "docs/work-items", "docs/reference"] {
        let path = root.join(dir);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if !metadata.is_dir() => {
                return Err(ObserverError::State {
                    path,
                    message: "checklist requires a regular document directory".into(),
                });
            }
            Err(source) if source.kind() != std::io::ErrorKind::NotFound => {
                return Err(ObserverError::Read { path, source });
            }
            _ => {}
        }
    }
    let policy = documentation_projection_policy(root)?;
    if !documentation_projection_is_required(root, contract, &policy)? {
        return Ok((DocumentationApplicability::NotApplicable, vec![]));
    }
    let gate_findings = documentation_projection_findings_for_phase(root, contract, false)?;
    let parity = HistoricalParityPolicy::built_in().ok();
    let id = &contract.work_item_id;
    let required_frontmatter = DOCUMENTATION_FRONTMATTER_KEYS
        .into_iter()
        .map(|field| (field.to_owned(), None))
        .chain(
            projection_identity_fields(id)
                .map(|(field, value)| (field.to_owned(), Some(value.to_owned()))),
        )
        .collect::<BTreeMap<_, _>>();
    let mut documents = Vec::new();
    for suffix in PROJECTION_LOCALE_SUFFIXES {
        let page = projection_page_path(id, suffix);
        let body = bounded_text(root, &page);
        let page_extra = body.as_ref().map_or_else(Vec::new, |text| {
            work_item_frontmatter_findings(Path::new(&page), text)
        });
        documents.push(document(
            contract,
            page,
            DocumentKind::WorkItemPage,
            required_frontmatter.clone(),
            &gate_findings,
            page_extra,
            None,
        ));
        let path = projection_parity_path(suffix);
        let body = bounded_text(root, &path);
        let clean_policy = parity
            .as_ref()
            .zip(body.as_ref())
            .filter(|(policy, text)| policy.mentions_omission_heading(Path::new(&path), text));
        let template = clean_policy
            .and_then(|(policy, _)| policy.pending_work_item_row(Path::new(&path), id))
            .map(|(table_header, pending_row)| CleanParityTemplate {
                table_header,
                pending_row,
            });
        let mut extras = Vec::new();
        if let Some((policy, text)) = clean_policy
            && !policy.is_omission(Path::new(&path), text)
        {
            extras.push(format!("{path}: malformed historical omission declaration"));
        }
        documents.push(document(
            contract,
            path,
            DocumentKind::ParityRegistration,
            BTreeMap::new(),
            &gate_findings,
            extras,
            template,
        ));
    }
    Ok((DocumentationApplicability::Required, documents))
}

fn bounded_text(root: &Path, path: &str) -> Option<String> {
    let path = root.join(path);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > 1024 * 1024 {
        return None;
    }
    String::from_utf8(read_governance_bytes(&path).ok()?).ok()
}

fn document(
    contract: &Contract,
    path: String,
    kind: DocumentKind,
    required_frontmatter: BTreeMap<String, Option<String>>,
    gate_findings: &[String],
    mut findings: Vec<String>,
    clean_parity_template: Option<CleanParityTemplate>,
) -> ChecklistDocument {
    findings.extend(
        gate_findings
            .iter()
            .filter(|finding| finding.split(':').nth(1) == Some(path.as_str()))
            .cloned(),
    );
    findings.sort();
    findings.dedup();
    let status = if findings.is_empty() {
        DocumentStatus::NoPreparationIssueFound
    } else if declared_scope_allows_path(&contract.scope, &contract.out_of_scope, &path) {
        DocumentStatus::NeedsPreparation
    } else {
        DocumentStatus::OutsideDeclaredScope
    };
    let page_template = (kind == DocumentKind::WorkItemPage).then(|| {
        let mut lines = vec!["---".to_owned()];
        lines.extend(
            required_frontmatter
                .iter()
                .map(|(key, value)| format!("{key}: {}", value.as_deref().unwrap_or("<fill in>"))),
        );
        lines.push("---".to_owned());
        lines.push(String::new());
        lines.join("\n")
    });
    ChecklistDocument {
        path,
        kind,
        status,
        required_frontmatter,
        page_template,
        findings,
        clean_parity_template,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn contract(scope: &[&str]) -> Contract {
        serde_json::from_value(json!({
            "protocolVersion":1,
            "repositoryId":"fixture",
            "workItemId":"WI-990-checklist",
            "intent":"test the preflight checklist",
            "goal":"discover requirements before editing",
            "scope":scope,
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
        .unwrap()
    }

    #[test]
    fn pre_push_checks_are_planned_from_registered_impact_inputs() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let projection = contract(&["crates/cockpit-repository/src/execution_checklist.rs"]);
        assert!(
            execution_checklist(root, &projection)
                .pre_push_checks
                .is_empty()
        );
        fs::create_dir_all(root.join("tests/ci")).unwrap();
        fs::write(root.join("tests/ci/repository_gate_manifest.json"), b"{}").unwrap();

        let planned = execution_checklist(root, &projection).pre_push_checks;
        assert_eq!(planned.len(), 1);
        assert_eq!(planned[0].id, "projection_lifecycle");
        assert_eq!(
            planned[0].command,
            [
                "cargo",
                "test",
                "--locked",
                "-p",
                "cockpit-repository",
                "--test",
                "lifecycle_entry",
            ]
        );
        assert!(!planned[0].reason.is_empty());
        let shared = contract(&["crates/cockpit-repository/src/lib.rs"]);
        let planned = execution_checklist(root, &shared).pre_push_checks;
        assert_eq!(
            planned
                .iter()
                .map(|check| check.id.as_str())
                .collect::<Vec<_>>(),
            ["projection_lifecycle", "resource_closeout"]
        );
        let unrelated = contract(&["docs/reference/commands.md"]);
        assert!(
            execution_checklist(root, &unrelated)
                .pre_push_checks
                .is_empty()
        );
    }

    #[test]
    fn pre_push_plan_uses_real_git_changes_and_detects_source_drift() {
        let fixture = crate::tests::initialized_git_fixture();
        let root = fixture.path();
        let relative = "crates/cockpit-repository/src/execution_checklist.rs";
        fs::create_dir_all(root.join(relative).parent().unwrap()).unwrap();
        fs::write(root.join(relative), b"baseline").unwrap();
        fs::create_dir_all(root.join("tests/ci")).unwrap();
        fs::write(root.join("tests/ci/repository_gate_manifest.json"), b"{}").unwrap();
        fs::write(root.join(".gitignore"), b".ai/\n").unwrap();
        fs::write(root.join("README.md"), b"baseline readme").unwrap();
        let git = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .args(args)
                .current_dir(root)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        git(&["add", "."]);
        git(&[
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "baseline",
        ]);
        let mut active = contract(&["crates/**", "README.md"]);
        active.base_revision = git(&["rev-parse", "HEAD"]);
        let contract_path = root.join(".ai/work-items/active/WI-990-checklist.contract.json");
        fs::create_dir_all(contract_path.parent().unwrap()).unwrap();
        fs::write(contract_path, serde_json::to_vec(&active).unwrap()).unwrap();

        fs::write(root.join("README.md"), b"unrelated change").unwrap();
        assert!(
            pre_push_regression_plan(root, "WI-990-checklist")
                .unwrap()
                .checks
                .is_empty()
        );
        fs::write(root.join(relative), b"rule change").unwrap();
        let plan = pre_push_regression_plan(root, "WI-990-checklist").unwrap();
        assert_eq!(plan.checks.len(), 1);
        assert_eq!(plan.checks[0].id, "projection_lifecycle");
        assert_eq!(
            pre_push_regression_plan(root, "WI-990-checklist").unwrap(),
            plan
        );
        fs::write(root.join(relative), b"new rule change").unwrap();
        let drift = pre_push_regression_plan(root, "WI-990-checklist").unwrap();
        assert_eq!(drift.checks, plan.checks);
        assert_ne!(drift, plan);
    }

    #[test]
    fn public_help_preparation_appears_from_scope_before_any_command_changes() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let cli = contract(&["crates/cockpit-cli/src/main.rs"]);
        assert!(
            execution_checklist(root, &cli)
                .public_help_preparation
                .is_none()
        );
        fs::create_dir_all(root.join("tests/ci")).unwrap();
        fs::write(
            root.join("tests/ci/repository_gate_manifest.json"),
            include_bytes!("../../../tests/ci/repository_gate_manifest.json"),
        )
        .unwrap();
        let item = execution_checklist(root, &cli)
            .public_help_preparation
            .unwrap();
        assert_eq!(item.gate_id, "ci_public_help");
        assert_eq!(
            item.command_references,
            [
                "docs/reference/commands.md",
                "docs/reference/commands.ja.md",
                "docs/reference/commands.zh-CN.md"
            ]
        );
        assert_eq!(item.command.first().map(String::as_str), Some("cargo"));
        assert_eq!(item.command.last().map(String::as_str), Some("public_help"));
        let unrelated = contract(&["crates/cockpit-core/src/**"]);
        assert!(
            execution_checklist(root, &unrelated)
                .public_help_preparation
                .is_none()
        );
        let inherited = contract(&["crates/cockpit-cli/**"]);
        assert!(
            execution_checklist(root, &inherited)
                .public_help_preparation
                .is_some()
        );
    }

    #[test]
    fn requirements_recompute_without_adding_unrelated_documentation() {
        let dir = tempfile::tempdir().unwrap();
        let original = contract(&["src/**"]);
        let checklist = execution_checklist(dir.path(), &original);
        assert_eq!(
            checklist.documentation,
            DocumentationApplicability::NotApplicable
        );
        assert!(checklist.documents.is_empty());
        assert_eq!(
            checklist.evidence,
            [
                ChecklistEvidence {
                    kind: EvidenceKind::RequiredEvidenceClass,
                    stage: EvidenceStage::BeforeFinish,
                    path_or_class: "verification".to_owned(),
                    status: Some(VerificationReceiptStatus::PendingGeneration),
                },
                ChecklistEvidence {
                    kind: EvidenceKind::RuntimeRecord,
                    stage: EvidenceStage::BeforeFinish,
                    path_or_class: ".ai/evidence/WI-990-checklist.verification.json".to_owned(),
                    status: Some(VerificationReceiptStatus::PendingGeneration),
                },
            ],
        );

        let mut amended = original;
        amended
            .scope
            .push("docs/reference/reference-parity.md".to_owned());
        let checklist = execution_checklist(dir.path(), &amended);
        assert_eq!(
            checklist.documentation,
            DocumentationApplicability::Required
        );
        assert_eq!(checklist.documents.len(), 6);
        assert!(
            checklist
                .documents
                .iter()
                .any(|document| document.status == DocumentStatus::OutsideDeclaredScope)
        );
    }

    #[test]
    fn draft_regression_projects_the_gate_metadata_and_pending_clean_parity_row() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let contract = contract(&["docs/work-items/**", "docs/reference/**"]);
        let page = root.join("docs/work-items/WI-990-checklist.md");
        let parity = root.join("docs/reference/reference-parity.md");
        fs::create_dir_all(page.parent().unwrap()).unwrap();
        fs::create_dir_all(parity.parent().unwrap()).unwrap();
        let fixture_policy: serde_json::Value = serde_json::from_str(include_str!(
            "../../cockpit-verification/src/historical_parity_policy.json"
        ))
        .unwrap();
        let baseline = fixture_policy["locales"]["en"]["omission"]
            .as_str()
            .unwrap();
        fs::write(&page, "---\nworkItemId: WI-990-checklist\nlastVerifiedBy: WI-990-checklist\nstatus: in_progress\n---\n").unwrap();
        fs::write(
            &parity,
            format!("{baseline}\n\n| WI-990-checklist | In progress | temporary notes |\n"),
        )
        .unwrap();

        let checklist = execution_checklist(root, &contract);
        let page_result = &checklist.documents[0];
        assert_eq!(page_result.status, DocumentStatus::NeedsPreparation);
        for key in ["author", "title", "description", "audience", "authority"] {
            assert!(page_result.required_frontmatter.contains_key(key));
            assert!(
                page_result
                    .findings
                    .iter()
                    .any(|finding| finding.ends_with(&format!("missing {key}:")))
            );
        }
        let parity_result = &checklist.documents[1];
        assert_eq!(parity_result.status, DocumentStatus::NeedsPreparation);
        assert!(
            parity_result
                .findings
                .iter()
                .any(|finding| finding.contains("malformed historical omission"))
        );
        let template = parity_result.clean_parity_template.as_ref().unwrap();
        let ready = format!(
            "{baseline}\n\n{}{}\n",
            template.table_header, template.pending_row
        );
        let policy = HistoricalParityPolicy::built_in().unwrap();
        assert!(policy.is_omission(&parity, &ready));
        assert!(!policy.is_omission(
            &parity,
            &ready.replace(".verification.json", ".unverified.json")
        ));
        let windows_checkout = ready.replace('\n', "\r\n");
        assert!(policy.is_omission(&parity, &windows_checkout));
        assert!(!policy.is_omission(
            &parity,
            &windows_checkout.replace(".verification.json", ".unverified.json")
        ));
        fs::write(&parity, windows_checkout).unwrap();
        let checklist = execution_checklist(root, &contract);
        assert_eq!(
            checklist.documents[1].status,
            DocumentStatus::NoPreparationIssueFound
        );
        assert!(
            !root
                .join(".ai/evidence/WI-990-checklist.verification.json")
                .exists()
        );
    }
}
