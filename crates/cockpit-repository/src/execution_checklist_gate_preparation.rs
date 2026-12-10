use super::super::{
    ObserverError, ScopeRelation, legacy_closeout_source, open_cap_directory_nofollow_strict,
    scope_pattern_relation_for_recovery,
};
use super::{Contract, ExecutionChecklist};
use cockpit_core::core_source_file_budget::IDENTITY_PATHS;
use cockpit_git::{GitError, GitRepository};
use cockpit_verification::gate_plan::{
    GateDefinition, GateManifest, PrePushRegression, load_manifest,
};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[path = "execution_checklist_preparation_rule.rs"]
mod preparation_rule;

use preparation_rule::{gate_preparation_disposition, missing_manifest_unavailable};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChecklistPrePushRegression {
    pub(super) id: String,
    pub(super) reason: String,
    pub(super) impact_inputs: Vec<String>,
    pub(super) command: Vec<String>,
}

const GATE_MANIFEST_PATH: &str = "tests/ci/repository_gate_manifest.json";
const GATE_MANIFEST_BYTES: &[u8] =
    include_bytes!("../../../tests/ci/repository_gate_manifest.json");
const GATE_MANIFEST_LIMIT: u64 = 1024 * 1024;
const PUBLIC_HELP_GATE: &str = "ci_public_help";

fn embedded_manifest() -> Result<&'static GateManifest, &'static str> {
    static MANIFEST: std::sync::OnceLock<Result<GateManifest, String>> = std::sync::OnceLock::new();
    MANIFEST
        .get_or_init(|| load_manifest(GATE_MANIFEST_BYTES).map_err(|error| error.to_string()))
        .as_ref()
        .map_err(String::as_str)
}

pub(super) fn preparation_registry(
    root: &Path,
) -> Result<Option<&'static [PrePushRegression]>, ObserverError> {
    let path = root.join(GATE_MANIFEST_PATH);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => {
            return Err(ObserverError::State {
                path,
                message: "pre-push regression registry must be a regular file".into(),
            });
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(ObserverError::Read { path, source }),
    }
    embedded_manifest()
        .map(|manifest| Some(manifest.pre_push_regressions.as_slice()))
        .map_err(|message| ObserverError::State {
            path,
            message: message.into(),
        })
}

pub(super) fn expects_core_manifest(root: &Path, base: Option<&str>) -> Result<bool, GitError> {
    let git = match GitRepository::discover(root) {
        Ok(git) => git,
        Err(GitError::NotRepository(_))
            if fs::symlink_metadata(root.join(".git"))
                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound) =>
        {
            return Ok(false);
        }
        Err(error) => return Err(error),
    };
    let head = git.committed_head_bounded();
    let head_is_core = match &head {
        Ok(head) => Some(git.committed_regular_paths_bounded(head, &IDENTITY_PATHS, 4096)?),
        Err(_) => None,
    };
    if head_is_core == Some(true) {
        return Ok(true);
    }
    if let Some(base) = base.filter(|base| {
        matches!(base.len(), 40 | 64)
            && base.bytes().all(|byte| byte.is_ascii_hexdigit())
            && head.as_deref().ok() != Some(*base)
    }) {
        if git.committed_regular_paths_bounded(base, &IDENTITY_PATHS, 4096)? {
            return Ok(true);
        }
    }
    head.map(|_| false)
}

pub(super) fn missing_manifest_affects_pre_push(
    scope: &[String],
    include_manifest_scope: bool,
) -> Result<bool, &'static str> {
    Ok(
        relevant_regressions(&embedded_manifest()?.pre_push_regressions, scope)
            .next()
            .is_some()
            || (include_manifest_scope && scopes_overlap(scope, GATE_MANIFEST_PATH)),
    )
}

pub(super) fn relevant_regressions<'checks, 'scope>(
    checks: &'checks [PrePushRegression],
    paths: &'scope [String],
) -> impl Iterator<Item = &'checks PrePushRegression> + use<'checks, 'scope> {
    checks.iter().filter(move |check| {
        check
            .impact_inputs
            .iter()
            .any(|input| scopes_overlap(paths, input))
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChecklistPublicHelp {
    pub(super) gate_id: String,
    pub(super) command_references: Vec<String>,
    pub(super) command: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum GatePreparationReason {
    ManifestUnavailable,
    InvalidManifest,
    RuntimeRegistryUnavailable,
    RuntimeRegistryMismatch,
}

enum GatePreparationDisposition<T> {
    ProjectTrustedChecks(T),
    NotApplicable,
    ShowAdvisory(GatePreparationReason),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GatePreparationAdvisory {
    reason: GatePreparationReason,
    work_item_id: String,
    manifest_path: String,
    next_step: String,
}

fn public_help_gate(manifest: &GateManifest) -> Option<&GateDefinition> {
    manifest
        .gates
        .iter()
        .find(|gate| gate.id == PUBLIC_HELP_GATE)
}

fn relevant_public_help_gate<'a>(
    manifest: &'a GateManifest,
    scope: &[String],
) -> Option<&'a GateDefinition> {
    public_help_gate(manifest).filter(|gate| {
        gate.impact_inputs
            .as_ref()
            .is_some_and(|inputs| inputs.iter().any(|input| scopes_overlap(scope, input)))
    })
}

fn scopes_overlap(scope: &[String], input: &str) -> bool {
    scope
        .iter()
        .any(|path| scope_pattern_relation_for_recovery(path, input) != ScopeRelation::Disjoint)
}

fn observe_gate_manifest(root: &Path) -> Result<Option<Vec<u8>>, GatePreparationReason> {
    let path = root.join(GATE_MANIFEST_PATH);
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Ok(metadata) if metadata.is_file() => {}
        _ => return Err(GatePreparationReason::ManifestUnavailable),
    }
    let read = || {
        let canonical = fs::canonicalize(root).map_err(|source| ObserverError::Read {
            path: root.to_owned(),
            source,
        })?;
        let root_dir = legacy_closeout_source::PinnedRoot::open(&canonical)?.directory()?;
        let tests = open_cap_directory_nofollow_strict(&root_dir, "tests", &root.join("tests"))?;
        let ci = open_cap_directory_nofollow_strict(&tests, "ci", &root.join("tests/ci"))?;
        legacy_closeout_source::read_regular_cap_bounded(
            &ci,
            "repository_gate_manifest.json",
            &path,
            GATE_MANIFEST_LIMIT,
        )
    };
    read()
        .map(Some)
        .map_err(|_| GatePreparationReason::ManifestUnavailable)
}

struct TrustedGatePreparation<'a> {
    help: Option<&'a GateDefinition>,
    regressions: Vec<&'a PrePushRegression>,
}

fn observe_gate_preparation(
    root: &Path,
    scope: &[String],
    base: &str,
) -> Result<Option<TrustedGatePreparation<'static>>, GatePreparationReason> {
    let checkout = observe_gate_manifest(root);
    let manifest_in_scope = scopes_overlap(scope, GATE_MANIFEST_PATH);
    let runtime =
        embedded_manifest().map_err(|_| GatePreparationReason::RuntimeRegistryUnavailable)?;
    let help = relevant_public_help_gate(runtime, scope);
    let regressions: Vec<_> = relevant_regressions(&runtime.pre_push_regressions, scope).collect();
    let known_relevant = help.is_some() || !regressions.is_empty() || manifest_in_scope;
    let bytes = match checkout {
        Ok(Some(bytes)) => bytes,
        Ok(None) => {
            return if missing_manifest_unavailable!(
                manifest_in_scope,
                known_relevant,
                expects_core_manifest(root, Some(base)).unwrap_or(true)
            ) {
                Err(GatePreparationReason::ManifestUnavailable)
            } else {
                Ok(None)
            };
        }
        Err(error) if known_relevant => return Err(error),
        Err(_) => return Ok(None),
    };

    if bytes != GATE_MANIFEST_BYTES {
        let candidate = match load_manifest(&bytes) {
            Ok(manifest) => manifest,
            Err(_) if known_relevant => return Err(GatePreparationReason::InvalidManifest),
            Err(_) => return Ok(None),
        };
        if relevant_public_help_gate(&candidate, scope) != help
            || !relevant_regressions(&candidate.pre_push_regressions, scope)
                .eq(regressions.iter().copied())
        {
            return Err(GatePreparationReason::RuntimeRegistryMismatch);
        }
    }

    Ok(known_relevant.then_some(TrustedGatePreparation { help, regressions }))
}

pub(super) fn project_gate_preparation(
    root: &Path,
    checklist: &mut ExecutionChecklist,
    contract: &Contract,
) {
    let observation = observe_gate_preparation(root, &contract.scope, &contract.base_revision);
    let TrustedGatePreparation { help, regressions } = match gate_preparation_disposition!(
        observation
    ) {
        GatePreparationDisposition::ProjectTrustedChecks(checks) => checks,
        GatePreparationDisposition::NotApplicable => return,
        GatePreparationDisposition::ShowAdvisory(reason) => {
            checklist.gate_preparation_advisory = Some(GatePreparationAdvisory {
                reason,
                work_item_id: contract.work_item_id.clone(),
                manifest_path: GATE_MANIFEST_PATH.into(),
                next_step: "Continue independent work. Review the gate manifest and the current runtime registry, then recheck the original Work Item. Do not infer that checks are unnecessary or run unreviewed commands.".into(),
            });
            return;
        }
    };
    checklist.public_help_preparation = help.map(|gate| ChecklistPublicHelp {
        gate_id: gate.id.clone(),
        command_references: gate
            .impact_inputs
            .iter()
            .flatten()
            .filter(|path| path.ends_with(".md"))
            .cloned()
            .collect(),
        command: gate.command.clone(),
    });
    checklist.pre_push_checks = regressions
        .into_iter()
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
