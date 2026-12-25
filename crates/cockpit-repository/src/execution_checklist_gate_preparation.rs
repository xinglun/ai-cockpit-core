use super::super::{
    ObserverError, ScopeRelation, exact_path_is_under_prefix, legacy_closeout_source,
    normalized_scope_pattern, open_cap_directory_nofollow_strict, scope_pattern_has_glob,
    scope_pattern_is_unsafe, scope_pattern_matches_path, scope_pattern_relation_for_recovery,
    simple_scope_prefix, static_scope_prefix,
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

use preparation_rule::{
    gate_preparation_disposition, missing_manifest_unavailable,
    missing_manifest_unavailable_from_catalog, preparation_has_relevant_checks,
    scope_affects_preparation, scope_membership_may_intersect, scope_membership_proves_exclusion,
    scope_relation_may_intersect, scope_witness_exists,
};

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
    }) && git.committed_regular_paths_bounded(base, &IDENTITY_PATHS, 4096)?
    {
        return Ok(true);
    }
    head.map(|_| false)
}

pub(super) fn missing_manifest_affects_pre_push(
    scope: &[String],
    exclusions: &[String],
    include_manifest_scope: bool,
) -> Result<bool, &'static str> {
    Ok(relevant_regressions(
        &embedded_manifest()?.pre_push_regressions,
        scope,
        exclusions,
    )
    .next()
    .is_some()
        || (include_manifest_scope
            && scope_may_affect_input(scope, exclusions, GATE_MANIFEST_PATH)))
}

pub(super) fn relevant_regressions<'checks, 'scope>(
    checks: &'checks [PrePushRegression],
    paths: &'scope [String],
    exclusions: &'scope [String],
) -> impl Iterator<Item = &'checks PrePushRegression> + use<'checks, 'scope> {
    checks.iter().filter(move |check| {
        check
            .impact_inputs
            .iter()
            .any(|input| scope_may_affect_input(paths, exclusions, input))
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
    exclusions: &[String],
) -> Option<&'a GateDefinition> {
    public_help_gate(manifest).filter(|gate| {
        gate.impact_inputs.as_ref().is_some_and(|inputs| {
            inputs
                .iter()
                .any(|input| scope_may_affect_input(scope, exclusions, input))
        })
    })
}

fn scope_may_affect_input(scope: &[String], exclusions: &[String], input: &str) -> bool {
    let mut selected = false;
    for included in scope {
        if !patterns_may_intersect(included, input) {
            continue;
        }
        let mut proven_excluded = false;
        for excluded in exclusions {
            proven_excluded = scope_witness_exists!(
                proven_excluded,
                exclusion_covers_pattern(excluded, included)
                    || exclusion_covers_pattern(excluded, input)
            );
            if proven_excluded {
                break;
            }
        }
        selected =
            scope_witness_exists!(selected, scope_affects_preparation!(true, proven_excluded));
        if selected {
            break;
        }
    }
    selected
}

fn usable_scope_pattern(value: &str) -> Option<String> {
    let raw = value.trim().replace('\\', "/");
    if scope_pattern_is_unsafe(&raw) {
        return None;
    }
    let normalized = normalized_scope_pattern(&raw);
    (!normalized.is_empty()).then_some(normalized)
}

fn patterns_may_intersect(left: &str, right: &str) -> bool {
    let (Some(left), Some(right)) = (usable_scope_pattern(left), usable_scope_pattern(right))
    else {
        return true;
    };
    if !scope_pattern_has_glob(&left) {
        return scope_membership_may_intersect!(scope_pattern_matches_path(&right, &left));
    }
    if !scope_pattern_has_glob(&right) {
        return scope_membership_may_intersect!(scope_pattern_matches_path(&left, &right));
    }
    scope_relation_may_intersect!(scope_pattern_relation_for_recovery(&left, &right) => ScopeRelation::Disjoint)
}

fn exclusion_covers_pattern(excluded: &str, candidate: &str) -> bool {
    let (Some(excluded), Some(candidate)) = (
        usable_scope_pattern(excluded),
        usable_scope_pattern(candidate),
    ) else {
        return false;
    };
    if !scope_pattern_has_glob(&candidate) {
        return scope_membership_proves_exclusion!(scope_pattern_matches_path(
            &excluded, &candidate
        ));
    }
    if excluded == "**" {
        return true;
    }
    let Some(excluded_prefix) = simple_scope_prefix(&excluded) else {
        return false;
    };
    static_scope_prefix(&candidate)
        .is_some_and(|prefix| exact_path_is_under_prefix(&prefix, excluded_prefix))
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
    exclusions: &[String],
    base: &str,
) -> Result<Option<TrustedGatePreparation<'static>>, GatePreparationReason> {
    let checkout = observe_gate_manifest(root);
    let manifest_in_scope = scope_may_affect_input(scope, exclusions, GATE_MANIFEST_PATH);
    let runtime =
        embedded_manifest().map_err(|_| GatePreparationReason::RuntimeRegistryUnavailable)?;
    let help = relevant_public_help_gate(runtime, scope, exclusions);
    let regressions: Vec<_> =
        relevant_regressions(&runtime.pre_push_regressions, scope, exclusions).collect();
    let known_relevant =
        preparation_has_relevant_checks!(manifest_in_scope, help, regressions.len());
    let bytes = match checkout {
        Ok(Some(bytes)) => bytes,
        Ok(None) => {
            return if missing_manifest_unavailable_from_catalog!(
                manifest_in_scope,
                help,
                regressions.len(),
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
        if relevant_public_help_gate(&candidate, scope, exclusions) != help
            || !relevant_regressions(&candidate.pre_push_regressions, scope, exclusions)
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
    let observation = observe_gate_preparation(
        root,
        &contract.scope,
        &contract.out_of_scope,
        &contract.base_revision,
    );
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

#[cfg(test)]
mod effective_scope_tests {
    use super::*;

    #[test]
    fn exclusions_omit_only_proven_empty_intersections() {
        let scope = ["docs/**".into(), "src/**".into()];
        let exclusions = ["docs/reference/**".into(), "src/unknown?.rs".into()];
        assert!(!scope_may_affect_input(
            &scope,
            &exclusions,
            "docs/reference/commands.md"
        ));
        assert!(!scope_may_affect_input(
            &scope,
            &exclusions,
            "docs/reference/generated/*.md"
        ));
        assert!(scope_may_affect_input(&scope, &exclusions, "docs/**"));
        assert!(scope_may_affect_input(
            &scope,
            &exclusions,
            "src/unknown1.rs"
        ));
        assert!(!scope_may_affect_input(&scope, &exclusions, "other.rs"));
        assert!(!scope_may_affect_input(
            &["docs/example.txt".into()],
            &[],
            "docs/*.md"
        ));
    }
    #[test]
    fn ordinary_verification_prepush_witnesses_follow_bound_sources() {
        let registry = &embedded_manifest().unwrap().pre_push_regressions;
        let mut missing = Vec::new();
        for (id, path) in [
            (
                "cli_declared_native_linux_failure_pre_push",
                "crates/cockpit-repository/src/repository_facade/verification_route.rs",
            ),
            (
                "cli_declared_success_pre_push",
                "crates/cockpit-repository/src/repository_facade/verification_route.rs",
            ),
            (
                "declared_snapshot_root_pre_push",
                "crates/cockpit-repository/src/repository_facade/verification_route.rs",
            ),
            (
                "cli_declared_node_plan_pre_push",
                "crates/cockpit-repository/src/repository_facade/verification_route.rs",
            ),
            (
                "verification_environment_prefix_pre_push",
                "crates/cockpit-repository/src/verification_input_observation.rs",
            ),
        ] {
            let selected =
                relevant_regressions(registry, &[path.to_owned()], &[]).any(|row| row.id == id);
            println!("prepush={id}; path={path}; selected={selected}");
            if !selected {
                missing.push((id, path));
            }
        }
        assert!(missing.is_empty(), "missing: {missing:?}");
    }
}
