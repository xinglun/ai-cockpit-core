#[path = "execution_inventory/admission.rs"]
mod admission;

use super::{BYTE_LIMIT, Node, parse};
use crate::gate_plan::{CandidatePreflightKind, GateManifest};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};

pub const EXECUTION_INVENTORY_PATH: &str = "tests/ci/workflow-execution-inventory.json";

#[derive(Clone, Copy, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Lane {
    Local,
    ManifestDispatch,
    Hosted,
    Native,
    Release,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Registration {
    entry: String,
    digest: String,
    lane: Lane,
    #[serde(default)]
    local_ids: Vec<String>,
}

fn normalized(node: &Node<'_>) -> Value {
    match node {
        Node::Map(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| (key.to_string(), normalized(value)))
                .collect(),
        ),
        Node::Sequence(items) => Value::Array(items.iter().map(normalized).collect()),
        Node::Scalar(value, _) => Value::String(value.to_string()),
    }
}

fn without(mut value: Value, keys: &[&str]) -> Value {
    if let Some(map) = value.as_object_mut() {
        for key in keys {
            map.remove(*key);
        }
    }
    value
}

fn observe(file: &str, source: &str, found: &mut BTreeMap<String, String>) -> Result<(), String> {
    let parsed = parse(source)?;
    let root = parsed.map()?;
    let context = without(
        normalized(&parsed),
        &["jobs", "runs", "name", "description"],
    );
    let mut inspect = |job: &str, job_context: Value, steps: &[Node<'_>]| -> Result<(), String> {
        for (index, step) in steps.iter().enumerate() {
            let fields = step.map()?;
            if fields.contains_key("run") == fields.contains_key("uses") {
                return Err(format!(
                    "{file}:{job}: step {} requires one run or uses",
                    index + 1
                ));
            }
            let entry = format!("{file}:{job}:{}", index + 1);
            let data = json!([context, job_context, without(normalized(step), &["name"])]);
            let bytes = serde_json::to_vec(&data).map_err(|e| e.to_string())?;
            let digest = format!("{:x}", Sha256::digest(bytes));
            if found.insert(entry.clone(), digest).is_some() {
                return Err(format!("duplicate workflow execution entry {entry}"));
            }
        }
        Ok(())
    };
    if let Some(jobs) = root.get("jobs") {
        for (job, body) in jobs.map()? {
            if let Some(steps) = body.map()?.get("steps") {
                inspect(
                    job,
                    without(normalized(body), &["steps", "name"]),
                    steps.seq()?,
                )?;
            } else if body.map()?.get("uses").is_some() {
                inspect(job, Value::Null, std::slice::from_ref(body))?;
            } else {
                return Err(format!("{file}:{job} does not declare executable steps"));
            }
        }
    } else if let Some(action) = root.get("runs") {
        let fields = action.map()?;
        if fields.get("using").map(Node::scalar).transpose()? != Some("composite") {
            return Err(format!("unsupported local action execution mode: {file}"));
        }
        inspect(
            "composite",
            without(normalized(action), &["steps"]),
            fields
                .get("steps")
                .ok_or("composite action has no steps")?
                .seq()?,
        )?;
    } else {
        return Err(format!("not a workflow or local action: {file}"));
    }
    Ok(())
}

fn files(root: &Path, current: &Path, found: &mut Vec<String>) -> Result<(), String> {
    for item in fs::read_dir(root.join(current)).map_err(|e| e.to_string())? {
        let item = item.map_err(|e| e.to_string())?;
        let path = current.join(item.file_name());
        let kind = item.file_type().map_err(|e| e.to_string())?;
        if kind.is_symlink() {
            return Err(format!(
                "workflow execution path cannot be a symlink: {}",
                path.display()
            ));
        }
        if kind.is_dir() {
            files(root, &path, found)?;
        } else if kind.is_file()
            && matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("yml" | "yaml")
            )
        {
            found.push(
                path.components()
                    .map(|part| {
                        part.as_os_str()
                            .to_str()
                            .ok_or("workflow execution path is not UTF-8")
                    })
                    .collect::<Result<Vec<_>, _>>()?
                    .join("/"),
            );
        }
    }
    Ok(())
}

pub fn validate_workflow_execution_inventory(
    root: &Path,
    manifest: &GateManifest,
) -> Result<(), String> {
    let mut sources = Vec::new();
    files(root, Path::new(".github/workflows"), &mut sources)?;
    files(root, Path::new(".github/actions"), &mut sources)?;
    let mut found = BTreeMap::new();
    for file in sources {
        let source = read_regular(&root.join(&file))?;
        observe(&file, &source, &mut found)?;
    }
    compare(
        &found,
        &read_regular(&root.join(EXECUTION_INVENTORY_PATH))?,
        manifest,
    )
}

fn read_regular(path: &Path) -> Result<String, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !meta.is_file() || meta.len() > BYTE_LIMIT as u64 {
        return Err(format!(
            "invalid workflow execution input: {}",
            path.display()
        ));
    }
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn compare(
    found: &BTreeMap<String, String>,
    ledger: &str,
    manifest: &GateManifest,
) -> Result<(), String> {
    let mut registrations = BTreeMap::new();
    let mut findings = std::collections::BTreeSet::new();
    for item in serde_json::from_str::<Vec<Registration>>(ledger).map_err(|e| e.to_string())? {
        let invalid_registration =
            matches!(item.lane, Lane::Local | Lane::ManifestDispatch) == item.local_ids.is_empty();
        if invalid_registration
            || !item.local_ids.iter().all(|id| {
                manifest
                    .gates
                    .iter()
                    .any(|gate| gate.id == *id && gate.candidate_preflight.is_some())
                    || manifest
                        .pre_push_regressions
                        .iter()
                        .any(|check| check.id == *id)
            })
        {
            findings.insert(format!(
                "workflow execution entry has missing or invalid local evidence: {}",
                item.entry
            ));
        }
        let entry = item.entry.clone();
        if registrations.insert(entry.clone(), item).is_some() {
            findings.insert(format!(
                "duplicate workflow execution registration: {entry}"
            ));
        }
    }
    for (entry, actual) in found {
        let expected = registrations.remove(entry);
        let matches = expected.as_ref().is_some_and(|item| item.digest == *actual);
        if !admission::workflow_step_is_assigned!(expected.is_some(), matches) {
            findings.insert(if expected.is_none() {
                format!(
                    "unassigned workflow execution: {entry}; record where it runs before preflight"
                )
            } else {
                format!(
                    "workflow execution changed: {entry}; review command, context and evidence lane"
                )
            });
        }
    }
    for entry in registrations.keys() {
        findings.insert(format!("stale workflow execution registration: {entry}"));
    }
    for gate in &manifest.gates {
        let cargo_test = gate.command.first().is_some_and(|arg| arg == "cargo")
            && gate.command.get(1).is_some_and(|arg| arg == "test");
        if !admission::native_test_has_candidate_route!(
            !gate.native_evidence.is_empty(),
            cargo_test,
            gate.candidate_preflight == Some(CandidatePreflightKind::Behavior)
        ) {
            findings.insert(format!(
                "native behavior Gate {} is missing from candidate preflight",
                gate.id
            ));
        }
        let portable = gate.command.first().is_some_and(|arg| arg == "cargo")
            && gate
                .command
                .get(1)
                .is_some_and(|arg| matches!(arg.as_str(), "fmt" | "clippy" | "check"));
        if portable && gate.candidate_preflight != Some(CandidatePreflightKind::Command) {
            findings.insert(format!(
                "portable Gate {} is missing from candidate preflight",
                gate.id
            ));
        }
    }
    if admission::workflow_inventory_has_no_findings!(findings.len()) {
        Ok(())
    } else {
        Err(findings.into_iter().collect::<Vec<_>>().join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gate_plan::{REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest};

    #[test]
    fn checked_in_ci_release_and_actions_have_assigned_execution() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        validate_workflow_execution_inventory(&root, &manifest).unwrap();
        diagnostic_workflow_step_custody_rejects_drift(&root, &manifest);
        let mut missing_native_behavior = manifest.clone();
        let native_behavior = missing_native_behavior
            .gates
            .iter_mut()
            .find(|gate| {
                !gate.native_evidence.is_empty()
                    && gate.candidate_preflight == Some(CandidatePreflightKind::Behavior)
            })
            .expect("registered native behavior");
        let missing_id = native_behavior.id.clone();
        native_behavior.candidate_preflight = None;
        let failure = validate_workflow_execution_inventory(&root, &missing_native_behavior)
            .expect_err("native behavior without a candidate route must not be accepted");
        assert!(failure.contains(&missing_id), "{failure}");
        let mut missing_format = manifest;
        missing_format
            .gates
            .iter_mut()
            .find(|gate| gate.id == "workspace_format")
            .unwrap()
            .candidate_preflight = None;
        let failure = validate_workflow_execution_inventory(&root, &missing_format).unwrap_err();
        assert!(
            failure.contains("invalid local evidence") || failure.contains("workspace_format"),
            "{failure}"
        );
    }

    fn diagnostic_workflow_step_custody_rejects_drift(root: &Path, manifest: &GateManifest) {
        const WORKFLOW: &str = ".github/workflows/verification-ci.yml";
        let prefix = format!("{WORKFLOW}:verify:");
        let source = read_regular(&root.join(WORKFLOW)).unwrap();
        let ledger: Vec<Value> =
            serde_json::from_str(&read_regular(&root.join(EXECUTION_INVENTORY_PATH)).unwrap())
                .unwrap();
        let owns_only_hosted =
            |row: &Value| row["lane"] == "hosted" && row.get("localIds").is_none();
        let observed = |source: &str| {
            let mut entries = BTreeMap::new();
            observe(WORKFLOW, source, &mut entries).unwrap();
            entries
        };
        let declared = ledger
            .into_iter()
            .filter(|row| row["entry"].as_str().unwrap().starts_with(&prefix))
            .collect::<Vec<_>>();
        let actual = observed(&source);
        assert_eq!(declared.len(), 7);
        assert_eq!(actual.len(), 7);
        for index in 1..=7 {
            let key = format!("{prefix}{index}");
            let row = declared.iter().find(|row| row["entry"] == key).unwrap();
            assert!(owns_only_hosted(row), "{key} cannot be local or Release");
            assert_eq!(row["digest"].as_str(), actual.get(&key).map(String::as_str));
        }
        let check = |entries: &BTreeMap<String, String>, rows: &[Value]| {
            compare(entries, &serde_json::to_string(rows).unwrap(), manifest)
        };
        assert!(check(&actual, &declared).is_ok());

        let mut missing = declared.clone();
        missing.pop().unwrap();
        assert!(
            check(&actual, &missing)
                .unwrap_err()
                .contains(&format!("unassigned workflow execution: {prefix}7"))
        );

        let (without_upload, _) = source
            .split_once("      - name: Retain diagnostic evidence only")
            .unwrap();
        assert!(
            check(&observed(without_upload), &declared)
                .unwrap_err()
                .contains(&format!("stale workflow execution registration: {prefix}7"))
        );

        let with_extra = format!("{source}\n      - run: cargo --version\n");
        assert!(
            check(&observed(&with_extra), &declared)
                .unwrap_err()
                .contains(&format!("unassigned workflow execution: {prefix}8"))
        );

        let (before, build_and_rest) = source
            .split_once("      - name: Build trusted verification dispatcher")
            .unwrap();
        let (build_body, admit_and_rest) = build_and_rest
            .split_once("      - name: Admit exact diagnostic request")
            .unwrap();
        let (admit_body, after) = admit_and_rest
            .split_once("      - name: Checkout exact same-repository candidate")
            .unwrap();
        let reordered = format!(
            "{before}      - name: Admit exact diagnostic request{admit_body}      - name: Build trusted verification dispatcher{build_body}      - name: Checkout exact same-repository candidate{after}"
        );
        let error = check(&observed(&reordered), &declared).unwrap_err();
        for index in [3, 4] {
            assert!(error.contains(&format!("workflow execution changed: {prefix}{index}")));
        }

        let changed = source.replacen(
            "          retention-days: 7",
            "          retention-days: 8",
            1,
        );
        assert_ne!(changed, source);
        assert!(
            check(&observed(&changed), &declared)
                .unwrap_err()
                .contains(&format!("workflow execution changed: {prefix}7"))
        );

        let mut wrong_local_ids = declared.clone();
        wrong_local_ids[0]["localIds"] = json!(["ci_hci_optional_verification_dispatch"]);
        assert!(
            check(&actual, &wrong_local_ids)
                .unwrap_err()
                .contains("invalid local evidence")
        );

        let mut wrong_lane = declared[0].clone();
        wrong_lane["lane"] = json!("release");
        assert!(!owns_only_hosted(&wrong_lane));
    }

    #[test]
    fn execution_inventory_reports_independent_omissions_in_one_pass() {
        let mut manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let native = manifest
            .gates
            .iter_mut()
            .find(|gate| {
                !gate.native_evidence.is_empty()
                    && gate.candidate_preflight == Some(CandidatePreflightKind::Behavior)
            })
            .unwrap();
        native.candidate_preflight = None;
        let native_id = native.id.clone();
        let actual = BTreeMap::from([
            ("ci.yml:quality:1".to_owned(), "actual-a".to_owned()),
            ("release.yml:verify:1".to_owned(), "changed-b".to_owned()),
        ]);
        let ledger = json!([
            {"entry":"release.yml:verify:1", "digest":"original-b", "lane":"release"},
            {"entry":"release.yml:old:1", "digest":"stale-c", "lane":"release"},
            {"entry":"ci.yml:quality:1", "digest":"actual-a", "lane":"local",
                "localIds":["missing_candidate_gate"]}
        ])
        .to_string();
        let error = compare(&actual, &ledger, &manifest).unwrap_err();
        for finding in [
            "invalid local evidence: ci.yml:quality:1",
            "workflow execution changed: release.yml:verify:1",
            "stale workflow execution registration: release.yml:old:1",
            native_id.as_str(),
        ] {
            assert!(error.contains(finding), "missing {finding}: {error}");
        }
    }

    #[test]
    fn execution_inventory_rejects_unassigned_changed_and_stale_entries() {
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let old = "jobs:\n  quality:\n    runs-on: ubuntu\n    steps:\n      - run: cargo check --locked\n";
        let new = format!("{old}      - run: cargo test --locked\n");
        let mut original = BTreeMap::new();
        observe("ci.yml", old, &mut original).unwrap();
        let (entry, digest) = original.first_key_value().unwrap();
        let ledger = json!([{"entry":entry, "digest":digest, "lane":"hosted"}]).to_string();
        assert!(compare(&original, &ledger, &manifest).is_ok());
        let mut added = BTreeMap::new();
        observe("ci.yml", &new, &mut added).unwrap();
        assert!(
            compare(&added, &ledger, &manifest)
                .unwrap_err()
                .contains("unassigned workflow execution")
        );
        let mut modified = BTreeMap::new();
        observe("ci.yml", &old.replace("ubuntu", "windows"), &mut modified).unwrap();
        assert!(
            compare(&modified, &ledger, &manifest)
                .unwrap_err()
                .contains("workflow execution changed")
        );
        assert!(
            compare(&BTreeMap::new(), &ledger, &manifest)
                .unwrap_err()
                .contains("stale workflow execution registration")
        );
        let mislabelled =
            json!([{"entry":entry,"digest":digest,"lane":"local","localIds":["not_registered"]}])
                .to_string();
        assert!(
            compare(&original, &mislabelled, &manifest)
                .unwrap_err()
                .contains("invalid local evidence")
        );
    }
}
