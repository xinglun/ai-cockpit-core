use crate::{
    gate_plan::read_bounded_gate_evidence,
    gate_scope_matching::{normalize_gate_paths, wildcard_match},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub const GATE_ID: &str = "ci_retired_feature_policy";
pub const GATE_COMMAND: &[&str] = &[
    "cargo",
    "run",
    "--locked",
    "--offline",
    "--quiet",
    "-p",
    "cockpit-verification",
    "--bin",
    "cockpit-retirement-policy",
    "--",
    "--repo",
    ".",
];

pub(crate) mod admission;

const POLICY: &str = "tests/ci/retired_features.json";
const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Policy {
    schema_version: u32,
    features: Vec<Feature>,
    #[serde(default)]
    prepared_obligation_retirements: Vec<PreparedObligationRetirement>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum ObligationKind {
    Gate,
    PrePush,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PreparedObligationRetirement {
    kind: ObligationKind,
    retired_id: String,
    feature_id: String,
    successor_gate_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Feature {
    id: String,
    replacement: String,
    regression_gate_ids: Vec<String>,
    surfaces: Vec<Surface>,
    history: Vec<History>,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Surface {
    path: String,
    retired_text: String,
    #[serde(default)]
    matching: Matching,
}

#[derive(Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Matching {
    #[default]
    Literal,
    TokenSequence,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct History {
    path: String,
    reason: String,
}

#[derive(Deserialize)]
struct Manifest {
    gates: Vec<GateIdentity>,
}

#[derive(Deserialize)]
struct GateIdentity {
    id: String,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Audit {
    pub retired_features: usize,
    pub tracked_files_checked: usize,
    pub history_matches: usize,
    pub findings: Vec<Finding>,
    pub baseline_state: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub feature: String,
    pub path: String,
    pub line: usize,
    pub replacement: String,
}

pub fn prepared_retirement_checks(
    repository: &Path,
    base: &str,
    head: &crate::gate_plan::GateManifest,
    removed: &BTreeSet<crate::incremental_impact::ObligationId>,
) -> Result<BTreeSet<crate::incremental_impact::ObligationId>, String> {
    if removed.is_empty() {
        return Ok(BTreeSet::new());
    }
    let policy =
        baseline_policy(repository, base)?.ok_or("trusted base has no retirement registry")?;
    let declarations = prepared_retirement_declarations(&policy, removed)?;
    let mut checks = BTreeSet::new();
    for row in declarations {
        check_approved_retirement_successor(
            repository,
            base,
            head,
            &row.feature_id,
            &row.successor_gate_id,
        )?;
        checks.insert(crate::incremental_impact::ObligationId::Gate(
            row.successor_gate_id.clone(),
        ));
    }
    Ok(checks)
}

fn prepared_retirement_declarations<'a>(
    trusted: &'a Policy,
    removed: &BTreeSet<crate::incremental_impact::ObligationId>,
) -> Result<Vec<&'a PreparedObligationRetirement>, String> {
    use crate::incremental_impact::ObligationId;
    let mut declarations = Vec::new();
    for old in removed {
        let matching = trusted
            .prepared_obligation_retirements
            .iter()
            .filter(|item| match (&item.kind, old) {
                (ObligationKind::Gate, ObligationId::Gate(id))
                | (ObligationKind::PrePush, ObligationId::PrePush(id)) => id == &item.retired_id,
                _ => false,
            })
            .collect::<Vec<_>>();
        let [approval] = matching.as_slice() else {
            return Err(format!(
                "{old:?}: retirement needs one matching declaration in trusted base"
            ));
        };
        let baseline_feature_owns_successor = trusted.features.iter().any(|feature| {
            feature.id == approval.feature_id
                && feature
                    .regression_gate_ids
                    .contains(&approval.successor_gate_id)
        });
        if !admission::prepared_retirement_may_admit!(
            matching.len(),
            baseline_feature_owns_successor
        ) {
            return Err(format!(
                "{old:?}: successor is not a retirement regression in trusted base"
            ));
        }
        declarations.push(*approval);
    }
    Ok(declarations)
}

pub fn check_approved_retirement_successor(
    repository: &Path,
    base: &str,
    head: &crate::gate_plan::GateManifest,
    approved_feature: &str,
    successor: &str,
) -> Result<(), String> {
    let current: Policy = read_json(repository, POLICY)?;
    let feature = current
        .features
        .iter()
        .find(|row| row.id == approved_feature)
        .ok_or_else(|| format!("unknown approved retirement feature {approved_feature}"))?;
    if !feature.regression_gate_ids.iter().any(|id| id == successor) {
        return Err(format!(
            "{successor}: not a regression of retired feature {approved_feature}"
        ));
    }
    let gate = head
        .gates
        .iter()
        .find(|row| row.id == successor)
        .ok_or_else(|| format!("{successor}: retirement regression absent from candidate"))?;
    let exact = gate
        .command
        .iter()
        .position(|arg| arg == "--")
        .is_some_and(|index| {
            let harness = &gate.command[index + 1..];
            let mut names = BTreeSet::new();
            harness
                .iter()
                .filter(|arg| arg.as_str() == "--exact")
                .count()
                == 1
                && harness
                    .iter()
                    .filter(|arg| arg.as_str() != "--exact")
                    .all(|arg| {
                        !arg.is_empty()
                            && arg
                                .bytes()
                                .all(|byte| byte.is_ascii_alphanumeric() || b":_".contains(&byte))
                            && names.insert(arg)
                    })
                && !names.is_empty()
        });
    if gate.candidate_preflight != Some(crate::gate_plan::CandidatePreflightKind::Behavior)
        || !gate.command.first().is_some_and(|arg| arg == "cargo")
        || !gate.command.get(1).is_some_and(|arg| arg == "test")
        || !exact
    {
        return Err(format!(
            "{successor}: retirement requires an exact executable local regression"
        ));
    }
    let result = audit(repository, Some(base))?;
    if !result.findings.is_empty() {
        return Err(format!(
            "{approved_feature}: retirement policy still reports live findings"
        ));
    }
    Ok(())
}

pub fn audit(repository: &Path, base: Option<&str>) -> Result<Audit, String> {
    let root = repository
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let policy: Policy = read_json(&root, POLICY)?;
    let manifest: Manifest = read_json(&root, MANIFEST)?;
    if policy.schema_version != 1 || policy.features.is_empty() {
        return Err(
            "retirement registry must have schemaVersion 1 and at least one feature".into(),
        );
    }
    let baseline_state = match base {
        None => "not_compared",
        Some(base) => match baseline_policy(&root, base)? {
            None => "initial_enrollment",
            Some(baseline) => {
                preserve_retirements(&baseline, &policy)?;
                "preserved"
            }
        },
    };
    let registered: BTreeSet<_> = manifest.gates.iter().map(|gate| gate.id.as_str()).collect();
    let tracked = tracked_paths(&root)?;
    let mut keys = BTreeSet::new();
    let mut cache = BTreeMap::new();
    let mut result = Audit {
        retired_features: policy.features.len(),
        baseline_state,
        ..Audit::default()
    };
    for feature in policy.features {
        if !text_id(&feature.id)
            || !keys.insert(feature.id.clone())
            || feature.replacement.trim().is_empty()
            || feature.regression_gate_ids.is_empty()
            || feature.surfaces.is_empty()
        {
            return Err(format!(
                "{}: incomplete or duplicate retirement registration",
                feature.id
            ));
        }
        let mut regressions = BTreeSet::new();
        for id in &feature.regression_gate_ids {
            if !registered.contains(id.as_str()) || !regressions.insert(id) {
                return Err(format!(
                    "{}: missing or duplicate regression gate {id}",
                    feature.id
                ));
            }
        }
        let mut history = BTreeSet::new();
        for exception in &feature.history {
            if active_workflow(&exception.path) {
                return Err(format!(
                    "{}: active GitHub workflow cannot be a historical exception: {}",
                    feature.id, exception.path
                ));
            }
            if !canonical_path(&exception.path)
                || exception.path.contains(['*', '?'])
                || !tracked.contains(&exception.path)
                || exception.reason.trim().is_empty()
                || !history.insert(exception.path.as_str())
                || !feature
                    .surfaces
                    .iter()
                    .any(|surface| wildcard_match(&surface.path, &exception.path))
            {
                return Err(format!(
                    "{}: invalid historical exception {}",
                    feature.id, exception.path
                ));
            }
        }
        let mut seen = BTreeSet::new();
        for surface in &feature.surfaces {
            if !canonical_path(&surface.path)
                || surface.retired_text.trim().is_empty()
                || surface.retired_text.contains(['\r', '\n'])
                || surface.retired_text.len() > 512
            {
                return Err(format!(
                    "{}: invalid retirement surface {}",
                    feature.id, surface.path
                ));
            }
            let mut matched = false;
            for path in &tracked {
                if !wildcard_match(&surface.path, path) {
                    continue;
                }
                matched = true;
                let content = match cache.entry(path) {
                    std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        let contents = read_regular(&root, path)?;
                        let content = String::from_utf8(contents)
                            .map_err(|_| format!("{path}: retirement surface is not UTF-8"))?;
                        entry.insert(content)
                    }
                };
                for line in matching_lines(content, surface) {
                    if !seen.insert((path, line)) {
                        continue;
                    }
                    if history.contains(path.as_str()) {
                        result.history_matches += 1;
                    } else {
                        result.findings.push(Finding {
                            feature: feature.id.clone(),
                            path: path.clone(),
                            line: line + 1,
                            replacement: feature.replacement.clone(),
                        });
                    }
                }
            }
            if !matched {
                return Err(format!(
                    "{}: retirement surface {} matches no tracked files",
                    feature.id, surface.path
                ));
            }
        }
    }
    result.tracked_files_checked = cache.len();
    Ok(result)
}

fn baseline_policy(root: &Path, base: &str) -> Result<Option<Policy>, String> {
    if !matches!(base.len(), 40 | 64) || !base.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("retirement baseline commit must be a full Git object ID".into());
    }
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(root)
            .arg("--no-replace-objects")
            .args(args)
            .output()
            .map_err(|error| error.to_string())?;
        if !output.status.success() {
            return Err(format!(
                "cannot read retirement baseline commit {base}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(output.stdout)
    };
    let commit = git(&["rev-parse", "--verify", &format!("{base}^{{commit}}")])?;
    if String::from_utf8_lossy(&commit).trim() != base {
        return Err("retirement baseline commit must name the exact commit, not a tag".into());
    }
    git(&["merge-base", "--is-ancestor", base, "HEAD"])?;
    let entry = git(&["ls-tree", "-z", base, "--", POLICY])?;
    if entry.is_empty() {
        return Ok(None);
    }
    let suffix = format!("\t{POLICY}\0");
    if !entry.starts_with(b"100644 blob ")
        || !entry.ends_with(suffix.as_bytes())
        || entry.iter().filter(|byte| **byte == 0).count() != 1
    {
        return Err("retirement baseline registry is not a regular Git source blob".into());
    }
    let bytes = git(&["show", &format!("{base}:{POLICY}")])?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|error| format!("invalid retirement baseline registry: {error}"))
}

fn preserve_retirements(baseline: &Policy, current: &Policy) -> Result<(), String> {
    if baseline.schema_version != 1 || baseline.features.is_empty() {
        return Err("retirement baseline registry has an unsupported schema or is empty".into());
    }
    for previous in &baseline.features {
        let live = current
            .features
            .iter()
            .find(|entry| entry.id == previous.id)
            .ok_or_else(|| format!("removed retired feature {}", previous.id))?;
        for surface in &previous.surfaces {
            if !live.surfaces.contains(surface) {
                return Err(format!(
                    "{}: removed or narrowed retired surface {}",
                    previous.id, surface.path
                ));
            }
        }
        for regression in &previous.regression_gate_ids {
            if !live.regression_gate_ids.contains(regression) {
                return Err(format!(
                    "{}: removed retirement regression {regression}",
                    previous.id
                ));
            }
        }
        for history in &live.history {
            if !previous
                .history
                .iter()
                .any(|entry| entry.path == history.path)
            {
                return Err(format!(
                    "{}: added historical exception {}",
                    previous.id, history.path
                ));
            }
        }
    }
    Ok(())
}

fn active_workflow(path: &str) -> bool {
    path.strip_prefix(".github/workflows/").is_some_and(|file| {
        !file.contains('/')
            && Path::new(file)
                .extension()
                .and_then(|part| part.to_str())
                .is_some_and(|extension| {
                    extension.eq_ignore_ascii_case("yml") || extension.eq_ignore_ascii_case("yaml")
                })
    })
}

fn matching_lines(content: &str, surface: &Surface) -> BTreeSet<usize> {
    match surface.matching {
        Matching::Literal => content
            .lines()
            .enumerate()
            .filter(|(_, line)| line.contains(&surface.retired_text))
            .map(|(line, _)| line)
            .collect(),
        Matching::TokenSequence => {
            let needle = tokens(&surface.retired_text)
                .map(|(text, _)| text)
                .collect::<Vec<_>>();
            if needle.is_empty() {
                return BTreeSet::new();
            }
            let mut found = BTreeSet::new();
            let mut window = std::collections::VecDeque::with_capacity(needle.len());
            for token in tokens(content) {
                if window.len() == needle.len() {
                    window.pop_front();
                }
                window.push_back(token);
                if window
                    .iter()
                    .map(|(text, _)| *text)
                    .eq(needle.iter().copied())
                {
                    found.insert(window[0].1);
                }
            }
            found
        }
    }
}

fn tokens(mut text: &str) -> impl Iterator<Item = (&str, usize)> {
    let mut line = 0;
    std::iter::from_fn(move || {
        let trimmed = text.trim_start();
        line += text[..text.len() - trimmed.len()]
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count();
        let first = trimmed.chars().next()?;
        let word = |character: char| character.is_alphanumeric() || character == '_';
        let end = if word(first) {
            trimmed
                .char_indices()
                .find(|(_, character)| !word(*character))
                .map_or(trimmed.len(), |(index, _)| index)
        } else {
            first.len_utf8()
        };
        let token = &trimmed[..end];
        text = &trimmed[end..];
        Some((token, line))
    })
}

fn text_id(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn canonical_path(path: &str) -> bool {
    normalize_gate_paths(&[path.to_owned()]).is_ok_and(|normalized| normalized == [path])
}

fn tracked_paths(root: &Path) -> Result<BTreeSet<String>, String> {
    let git = |args: &[&str]| -> Result<Vec<u8>, String> {
        let output = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .map_err(|error| error.to_string())?;
        if !output.status.success() {
            return Err(format!(
                "cannot read Git source inventory: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(output.stdout)
    };
    if !matches!(
        git(&["rev-parse", "--show-prefix"])?.as_slice(),
        b"\n" | b"\r\n"
    ) {
        return Err("retirement gate requires the checkout root".into());
    }
    git(&["ls-files", "--cached", "-z"])?
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| {
            let path = std::str::from_utf8(path).map_err(|_| "tracked path is not UTF-8")?;
            if !canonical_path(path) {
                return Err(format!("invalid tracked path {path}"));
            }
            Ok(path.to_owned())
        })
        .collect()
}

fn read_json<T: serde::de::DeserializeOwned>(root: &Path, path: &str) -> Result<T, String> {
    serde_json::from_slice(&read_regular(root, path)?).map_err(|error| format!("{path}: {error}"))
}

fn read_regular(root: &Path, relative: &str) -> Result<Vec<u8>, String> {
    let mut path = PathBuf::from(root);
    for part in relative.split('/') {
        path.push(part);
        let metadata =
            fs::symlink_metadata(&path).map_err(|error| format!("{relative}: {error}"))?;
        if metadata.file_type().is_symlink() {
            return Err(format!(
                "{relative}: retirement surface must not follow a symlink"
            ));
        }
    }
    if path.canonicalize().ok().as_ref() != Some(&path) || !path.is_file() {
        return Err(format!(
            "{relative}: retirement surface must be a regular source file"
        ));
    }
    let file = fs::File::open(path).map_err(|error| format!("{relative}: {error}"))?;
    read_bounded_gate_evidence(file).map_err(|error| format!("{relative}: {error}"))
}

#[cfg(test)]
mod prepared_retirement_tests {
    use super::*;
    use crate::incremental_impact::ObligationId;

    #[test]
    fn retirement_requires_unique_baseline_binding_and_typed_id() {
        let mut trusted: Policy = serde_json::from_value(serde_json::json!({
            "schemaVersion": 1,
            "features": [{
                "id": "old-feature", "replacement": "new-feature",
                "regressionGateIds": ["reject-old"], "surfaces": [], "history": []
            }]
        }))
        .unwrap();
        let removed = BTreeSet::from([ObligationId::PrePush("old-check".into())]);
        let approval = || PreparedObligationRetirement {
            kind: ObligationKind::PrePush,
            retired_id: "old-check".into(),
            feature_id: "old-feature".into(),
            successor_gate_id: "reject-old".into(),
        };
        assert!(prepared_retirement_declarations(&trusted, &removed).is_err());
        trusted.prepared_obligation_retirements.push(approval());
        assert_eq!(
            prepared_retirement_declarations(&trusted, &removed)
                .unwrap()
                .len(),
            1
        );
        let wrong_type = BTreeSet::from([ObligationId::Gate("old-check".into())]);
        assert!(prepared_retirement_declarations(&trusted, &wrong_type).is_err());
        trusted.prepared_obligation_retirements.push(approval());
        assert!(prepared_retirement_declarations(&trusted, &removed).is_err());
    }
}
