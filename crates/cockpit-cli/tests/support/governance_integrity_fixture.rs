use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

pub const TEST_WORKSPACE_MARKER: &str = ".cockpit-test-fixture-root";
pub const TEST_WORKSPACE_MARKER_CONTENTS: &[u8] = b"cockpit synthetic fixture workspace v1\n";

pub fn build_fixture(
    spec_path: &Path,
    layout_path: &Path,
    output_path: &Path,
) -> Result<(), String> {
    let spec: Value = serde_json::from_slice(
        &fs::read(spec_path).map_err(|error| format!("read fixture spec: {error}"))?,
    )
    .map_err(|error| format!("parse fixture spec: {error}"))?;
    let layout: Value = serde_json::from_slice(
        &fs::read(layout_path).map_err(|error| format!("read fixture layout: {error}"))?,
    )
    .map_err(|error| format!("parse fixture layout: {error}"))?;
    validate_spec(&spec)?;
    let output = temporary_output_path(output_path)?;
    fs::create_dir(&output).map_err(|error| format!("create fixture output: {error}"))?;
    let result = build_at(&spec, &layout, &output);
    if result.is_err() {
        let _ = fs::remove_dir_all(&output);
    }
    result
}

pub fn run_from_args<I>(arguments: I) -> Result<(), String>
where
    I: IntoIterator<Item = OsString>,
{
    let mut parsed = BTreeMap::new();
    let mut values = arguments.into_iter();
    while let Some(flag) = values.next() {
        let key = flag
            .into_string()
            .map_err(|_| "fixture arguments must be UTF-8".to_owned())?;
        if !matches!(key.as_str(), "--spec" | "--layout" | "--output") {
            return Err(format!("unknown fixture argument: {key}"));
        }
        let value = values
            .next()
            .ok_or_else(|| format!("missing value for {key}"))?
            .into_string()
            .map_err(|_| format!("value for {key} must be UTF-8"))?;
        if parsed.insert(key.clone(), PathBuf::from(value)).is_some() {
            return Err(format!("duplicate fixture argument: {key}"));
        }
    }
    let spec = parsed
        .get("--spec")
        .ok_or_else(|| "missing --spec".to_owned())?;
    let layout = parsed
        .get("--layout")
        .ok_or_else(|| "missing --layout".to_owned())?;
    let output = parsed
        .get("--output")
        .ok_or_else(|| "missing --output".to_owned())?;
    validate_fixture_inputs(spec, layout)?;
    build_fixture(spec, layout, output)
}

fn validate_fixture_inputs(spec: &Path, layout: &Path) -> Result<(), String> {
    let fixture_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("tests/ci/fixtures/governance-integrity")
        .canonicalize()
        .map_err(|error| format!("resolve synthetic fixture source: {error}"))?;
    for (label, path) in [("spec", spec), ("layout", layout)] {
        let resolved = path
            .canonicalize()
            .map_err(|error| format!("resolve fixture {label}: {error}"))?;
        if !resolved.is_file()
            || (!resolved.starts_with(&fixture_root) && !has_test_workspace(&resolved)?)
        {
            return Err(format!(
                "fixture {label} must be checked-in or generated in a test-owned workspace"
            ));
        }
    }
    Ok(())
}

fn temporary_output_path(path: &Path) -> Result<PathBuf, String> {
    let parent = path
        .parent()
        .ok_or_else(|| "fixture output must have a parent".to_owned())?
        .canonicalize()
        .map_err(|error| format!("resolve fixture output parent: {error}"))?;
    let temporary_root = std::env::temp_dir()
        .canonicalize()
        .map_err(|error| format!("resolve system temporary directory: {error}"))?;
    let source_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .map_err(|error| format!("resolve source root: {error}"))?;
    if parent.starts_with(&source_root) {
        return Err("fixture output must be outside the source tree".to_owned());
    }
    if !parent.starts_with(&temporary_root) {
        return Err("fixture output must be below the system temporary directory".to_owned());
    }
    if !has_test_workspace(&parent)? {
        return Err("fixture output parent must be a test-owned workspace".to_owned());
    }
    let name = path
        .file_name()
        .filter(|name| *name != "." && *name != "..")
        .ok_or_else(|| "fixture output must name a new directory".to_owned())?;
    let output = parent.join(name);
    match fs::symlink_metadata(&output) {
        Ok(_) => Err("fixture output already exists".to_owned()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(output),
        Err(error) => Err(format!("inspect fixture output: {error}")),
    }
}

fn has_test_workspace(path: &Path) -> Result<bool, String> {
    let temporary_root = std::env::temp_dir()
        .canonicalize()
        .map_err(|error| format!("resolve system temporary directory: {error}"))?;
    let start = if path.is_file() {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    let mut current = Some(start);
    while let Some(directory) = current {
        if !directory.starts_with(&temporary_root) {
            return Ok(false);
        }
        let marker = directory.join(TEST_WORKSPACE_MARKER);
        match fs::read(marker) {
            Ok(contents) if contents == TEST_WORKSPACE_MARKER_CONTENTS => return Ok(true),
            Ok(_) => return Err("invalid test fixture workspace marker".to_owned()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("read test fixture workspace marker: {error}")),
        }
        if directory == temporary_root {
            break;
        }
        current = directory.parent();
    }
    Ok(false)
}

fn validate_spec(spec: &Value) -> Result<(), String> {
    let items = spec
        .get("workItems")
        .and_then(Value::as_array)
        .ok_or_else(|| "fixture spec workItems must be an array".to_owned())?;
    for item in items {
        let id = item
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "fixture Work Item id must be a string".to_owned())?;
        validate_component(id, "Work Item id")?;
        if let Some(decision) = item.get("terminalDecision") {
            let decision = decision
                .as_str()
                .ok_or_else(|| "terminalDecision must be a string".to_owned())?;
            if !matches!(decision, "close" | "recovery" | "finalize") {
                return Err(format!("unsupported terminalDecision fixture: {decision}"));
            }
        }
    }
    if let Some(problems) = spec.get("problems") {
        for problem in problems
            .as_array()
            .ok_or_else(|| "fixture spec problems must be an array".to_owned())?
        {
            let id = problem
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "fixture problem id must be a string".to_owned())?;
            validate_component(id, "problem id")?;
        }
    }
    Ok(())
}

fn validate_component(value: &str, label: &str) -> Result<(), String> {
    let allowed = value
        .strip_prefix("WI-")
        .map(|suffix| {
            suffix
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
        .unwrap_or_else(|| {
            value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        });
    if value.is_empty() || value.contains("..") || !allowed {
        return Err(format!("invalid fixture {label}: {value}"));
    }
    Ok(())
}

fn build_at(spec: &Value, layout: &Value, root: &Path) -> Result<(), String> {
    let repository_id = format!("sha256:{}", "b".repeat(64));
    let runtime_digest = format!("sha256:{}", "a".repeat(64));
    let runtime_version = "0.2.23";
    let version = spec
        .get("currentRelease")
        .and_then(Value::as_str)
        .unwrap_or("9.9.9");
    write_value(
        root,
        "cargo-metadata.json",
        &json!({"packages":[{"name":"fixture-package","version":version,"source":null}]}),
    )?;
    write_value(
        root,
        ".ai/project.json",
        &json!({"repositoryId":repository_id}),
    )?;
    write_value(
        root,
        "docs/reference/pending-parity-registry.json",
        &layout["registrySeed"],
    )?;
    let locales = layout["locales"]
        .as_array()
        .ok_or_else(|| "fixture layout locales must be an array".to_owned())?;
    let mut rows: BTreeMap<String, Vec<String>> = locales
        .iter()
        .map(|locale| {
            locale
                .get("parityPath")
                .and_then(Value::as_str)
                .map(|path| (path.to_owned(), Vec::new()))
                .ok_or_else(|| "fixture locale requires parityPath".to_owned())
        })
        .collect::<Result<_, _>>()?;
    let work_item_document = layout["workItemDocument"]
        .as_array()
        .ok_or_else(|| "fixture layout workItemDocument must be an array".to_owned())?
        .iter()
        .map(|line| {
            line.as_str()
                .ok_or_else(|| "fixture workItemDocument lines must be strings".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?
        .join("\n");
    let current_classifications = string_list(layout, "currentClassifications")?;
    let default_classification = string_field(layout, "defaultClassification")?;
    let default_decision = string_field(layout, "defaultTerminalDecision")?;
    let items = spec["workItems"]
        .as_array()
        .ok_or_else(|| "fixture spec workItems must be an array".to_owned())?;
    for item in items {
        let work_item = string_field(item, "id")?;
        let classification = item
            .get("classification")
            .and_then(Value::as_str)
            .unwrap_or(default_classification);
        let current = current_classifications.contains(&classification);
        let created_at = if current {
            "2026-02-01T00:00:00Z"
        } else {
            "2025-01-01T00:00:00Z"
        };
        let decision = item
            .get("terminalDecision")
            .and_then(Value::as_str)
            .unwrap_or(default_decision);
        let base_revision = "2".repeat(40);
        let mut contract = json!({
            "baseRevision":base_revision,
            "createdAt":created_at,
            "repositoryId":repository_id,
            "workItemId":work_item
        });
        if classification == "current_archive_timestamp" {
            contract.as_object_mut().unwrap().remove("createdAt");
        }
        let receipt_base_branch = item
            .get("receiptBaseBranch")
            .and_then(Value::as_str)
            .unwrap_or("main");
        let receipt_branch = "codex/fixture";
        let receipt_url = "https://github.com/example/fixture/pull/999";
        let receipt_worktree = root
            .canonicalize()
            .map_err(|error| format!("resolve fixture path: {error}"))?
            .display()
            .to_string();
        if decision == "finalize" {
            contract["resourceContext"] = json!({
                "baseBranch":receipt_base_branch,
                "baseRemote":"origin",
                "branch":receipt_branch,
                "provider":"github",
                "pullRequest":receipt_url,
                "worktree":receipt_worktree
            });
        }
        let archive = Path::new(".ai/work-items/archive");
        let contract_relative = archive.join(format!("{work_item}.contract.json"));
        write_value(root, &contract_relative, &contract)?;
        let contract_digest = format!(
            "sha256:{}",
            hex::encode(Sha256::digest(
                fs::read(root.join(&contract_relative))
                    .map_err(|error| format!("read fixture contract: {error}"))?,
            ))
        );
        if current {
            let status = layout["documentStatuses"]
                .get(decision)
                .or_else(|| layout["documentStatuses"].get(default_decision))
                .and_then(Value::as_str)
                .ok_or_else(|| "fixture document status is missing".to_owned())?;
            for locale in locales {
                let suffix = string_field(locale, "documentSuffix")?;
                let document = work_item_document
                    .replace("{workItemId}", work_item)
                    .replace("{status}", status);
                write_text(
                    root,
                    format!("docs/work-items/{work_item}{suffix}.md"),
                    &document,
                )?;
            }
            write_value(
                root,
                archive.join(format!("{work_item}.summary.json")),
                &json!({"workItemId":work_item}),
            )?;
            write_value(
                root,
                archive.join(format!("{work_item}.archive.json")),
                &json!({
                    "createdAt":"2026-03-01T00:00:00Z",
                    "workItemId":work_item,
                    "state":if decision == "recovery" { "superseded" } else { "archived" }
                }),
            )?;
            write_value(
                root,
                archive.join(format!("{work_item}.outcome.json")),
                &json!({
                    "workItemId":work_item,
                    "decisionState":if decision == "recovery" { "red" } else { "green" },
                    "state":if decision == "recovery" { "blocked" } else { "finish_ready" }
                }),
            )?;
            let evidence = format!(".ai/evidence/{work_item}.verification.json");
            let decision_path = format!(".ai/decisions/{work_item}.{decision}.json");
            write_value(
                root,
                &evidence,
                &json!({
                    "passed":true,
                    "repositoryId":repository_id,
                    "runtimeDigest":runtime_digest,
                    "runtimeVersion":runtime_version,
                    "workItemId":work_item,
                    "state":"verified"
                }),
            )?;
            match decision {
                "close" => write_value(
                    root,
                    &decision_path,
                    &json!({
                        "workItemId":work_item,
                        "repositoryId":repository_id,
                        "state":"closed",
                        "decisionState":"confirmed",
                        "humanDecision":"approved",
                        "structuredDecision":{
                            "decision":"approved",
                            "actor":"fixture-human",
                            "authoritySource":"fixture-policy",
                            "reason":"Fixture close decision.",
                            "decidedAt":"2026-03-01T00:00:00Z",
                            "resumeCondition":"None.",
                            "evidenceRefs":[evidence],
                            "policyRefs":["fixture-policy"]
                        }
                    }),
                )?,
                "recovery" => write_value(
                    root,
                    &decision_path,
                    &json!({
                        "schemaVersion":1,
                        "workItemId":work_item,
                        "predecessorWorkItemId":work_item,
                        "successorWorkItemId":"WI-901-successor",
                        "decision":"supersede",
                        "repositoryId":repository_id,
                        "reason":"The predecessor is preserved as immutable blocked history.",
                        "evidenceRefs":[evidence]
                    }),
                )?,
                "finalize" => {
                    let invalid = item.get("invalidFinalize").and_then(Value::as_str);
                    let mut finalize_after = json!({
                        "branch":"present",
                        "pullRequest":"unmerged",
                        "worktree":"clean"
                    });
                    if invalid == Some("deleted_branch") {
                        finalize_after["branch"] = json!("deleted");
                    }
                    let mut finalize_result = json!({
                        "disposition":"blocked",
                        "failureCodes":["unmerged_pull_request"],
                        "unknownCodes":[]
                    });
                    if invalid == Some("retained") {
                        finalize_result["disposition"] = json!("retained");
                        finalize_result["failureCodes"] = json!([]);
                    }
                    let finalize_repository_id = if invalid == Some("foreign") {
                        format!("sha256:{}", "f".repeat(64))
                    } else {
                        repository_id.clone()
                    };
                    let head_revision = "1".repeat(40);
                    write_value(
                        root,
                        &decision_path,
                        &json!({
                            "after":finalize_after,
                            "branch":{
                                "headRevision":head_revision,
                                "name":receipt_branch,
                                "remote":"origin"
                            },
                            "contractDigest":contract_digest,
                            "provider":"github",
                            "pullRequest":{
                                "baseBranch":receipt_base_branch,
                                "baseRemote":"origin",
                                "baseRevision":base_revision,
                                "headRevision":head_revision,
                                "mergeCommit":null,
                                "number":999,
                                "url":receipt_url
                            },
                            "repositoryId":finalize_repository_id,
                            "resourceContext":contract["resourceContext"],
                            "result":finalize_result,
                            "reason":item.get("finalizeReason").and_then(Value::as_str)
                                .unwrap_or("awaiting_merge_close: fixture PR remains unmerged"),
                            "runtimeDigest":runtime_digest,
                            "runtimeVersion":runtime_version,
                            "worktree":{
                                "branch":receipt_branch,
                                "headRevision":head_revision,
                                "path":receipt_worktree,
                                "worktreeId":work_item
                            },
                            "workItemId":work_item
                        }),
                    )?;
                }
                _ => return Err(format!("unsupported terminalDecision fixture: {decision}")),
            }
        }
        let evidence_reference = if current {
            string_field(layout, "evidenceReference")?.replace("{workItemId}", work_item)
        } else {
            string_field(layout, "historicalEvidence")?.to_owned()
        };
        let decision_reference = if current {
            string_field(layout, "decisionReference")?
                .replace("{workItemId}", work_item)
                .replace("{decision}", decision)
        } else {
            string_field(layout, "historicalDecision")?.to_owned()
        };
        let short_id = work_item.split('-').take(2).collect::<Vec<_>>().join("-");
        for locale in locales {
            let relative = string_field(locale, "parityPath")?;
            let status_key = if current {
                "currentStatus"
            } else {
                "historicalStatus"
            };
            let status = string_field(locale, status_key)?;
            let separator = string_field(locale, "referenceSeparator")?;
            let row = string_field(layout, "parityRow")?
                .replace("{shortId}", &short_id)
                .replace("{status}", status)
                .replace("{evidence}", &evidence_reference)
                .replace("{separator}", separator)
                .replace("{decision}", &decision_reference);
            rows.get_mut(relative)
                .ok_or_else(|| format!("missing fixture parity path: {relative}"))?
                .push(row);
        }
    }
    for (relative, entries) in rows {
        write_text(root, relative, &format!("{}\n", entries.join("\n")))?;
    }
    apply_mutation(spec, root)?;
    write_problems(spec, root)?;
    build_repository_history(spec, root)?;
    Ok(())
}

fn apply_mutation(spec: &Value, root: &Path) -> Result<(), String> {
    let Some(mutation) = spec.get("mutation").and_then(Value::as_str) else {
        return Ok(());
    };
    let items = spec["workItems"].as_array().expect("validated workItems");
    let current = items.iter().find(|item| {
        item.get("classification")
            .and_then(Value::as_str)
            .is_some_and(|classification| {
                matches!(
                    classification,
                    "current_release" | "current_archive_timestamp"
                )
            })
    });
    let Some(current) = current else {
        return Ok(());
    };
    let work_item = string_field(current, "id")?;
    let contract = Path::new(".ai/work-items/archive").join(format!("{work_item}.contract.json"));
    let evidence = Path::new(".ai/evidence").join(format!("{work_item}.verification.json"));
    let close = Path::new(".ai/decisions").join(format!("{work_item}.close.json"));
    match mutation {
        "missing_work_item" => remove_file(root.join(contract), "fixture contract")?,
        "missing_evidence" => remove_file(root.join(evidence), "fixture evidence")?,
        "missing_close" => remove_file(root.join(close), "fixture close decision")?,
        "invalid_outcome" => write_value(
            root,
            Path::new(".ai/work-items/archive").join(format!("{work_item}.outcome.json")),
            &json!({"workItemId":work_item,"decisionState":"red"}),
        )?,
        "invalid_recovery" => {
            let recovery_item = items
                .iter()
                .find(|item| {
                    item.get("terminalDecision").and_then(Value::as_str) == Some("recovery")
                })
                .unwrap_or(current);
            let recovery_id = string_field(recovery_item, "id")?;
            let path = root
                .join(".ai/decisions")
                .join(format!("{recovery_id}.recovery.json"));
            let mut value: Value = serde_json::from_slice(
                &fs::read(&path).map_err(|error| format!("read fixture recovery: {error}"))?,
            )
            .map_err(|error| format!("parse fixture recovery: {error}"))?;
            value["repositoryId"] = json!(format!("sha256:{}", "f".repeat(64)));
            write_value(root, path.strip_prefix(root).unwrap_or(&path), &value)?;
        }
        "non_ancestor" => {}
        _ => return Err(format!("unsupported fixture mutation: {mutation}")),
    }
    Ok(())
}

fn write_problems(spec: &Value, root: &Path) -> Result<(), String> {
    if let Some(problems) = spec.get("problems").and_then(Value::as_array) {
        for problem in problems {
            let id = string_field(problem, "id")?;
            write_value(
                root,
                Path::new(".ai/problems").join(format!("{id}.json")),
                problem,
            )?;
        }
    }
    Ok(())
}

fn build_repository_history(spec: &Value, root: &Path) -> Result<(), String> {
    let Some(phase) = spec.get("repositoryPhase").and_then(Value::as_str) else {
        return Ok(());
    };
    let mut feature_receipts = BTreeMap::new();
    if phase == "feature" {
        for item in spec["workItems"].as_array().expect("validated workItems") {
            if item.get("terminalDecision").and_then(Value::as_str) != Some("finalize") {
                continue;
            }
            let id = string_field(item, "id")?;
            let relative = Path::new(".ai/decisions").join(format!("{id}.finalize.json"));
            let path = root.join(&relative);
            if path.is_file() {
                let receipt = serde_json::from_slice(
                    &fs::read(&path)
                        .map_err(|error| format!("read fixture finalize receipt: {error}"))?,
                )
                .map_err(|error| format!("parse fixture finalize receipt: {error}"))?;
                feature_receipts.insert(id.to_owned(), receipt);
                remove_file(path, "fixture finalize receipt")?;
            }
        }
    }
    git(root, ["init", "-q", "-b", "main"])?;
    git(root, ["config", "user.name", "Fixture"])?;
    git(root, ["config", "user.email", "fixture@example.invalid"])?;
    git(root, ["config", "gc.auto", "0"])?;
    git(root, ["config", "maintenance.auto", "false"])?;
    git(root, ["add", "."])?;
    git(root, ["commit", "-qm", "fixture"])?;
    git(
        root,
        ["update-ref", "refs/remotes/origin/main", "refs/heads/main"],
    )?;
    git(
        root,
        [
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    )?;
    match phase {
        "feature" => build_feature_history(spec, root, feature_receipts),
        "release_tag" | "main_merged" => build_merged_history(spec, root, phase),
        "main" => Ok(()),
        _ => Err(format!("unsupported repositoryPhase fixture: {phase}")),
    }
}

fn build_feature_history(
    spec: &Value,
    root: &Path,
    mut receipts: BTreeMap<String, Value>,
) -> Result<(), String> {
    git(root, ["checkout", "-qb", "codex/fixture"])?;
    let feature_head = git(root, ["rev-parse", "HEAD^{commit}"])?;
    for (work_item, receipt) in receipts.iter_mut() {
        receipt["branch"]["headRevision"] = json!(feature_head);
        receipt["pullRequest"]["headRevision"] = json!(feature_head);
        receipt["worktree"]["headRevision"] = json!(feature_head);
        write_value(
            root,
            Path::new(".ai/decisions").join(format!("{work_item}.finalize.json")),
            receipt,
        )?;
    }
    if spec["workItems"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item.get("terminalDecision").and_then(Value::as_str) == Some("finalize"))
    {
        let finalize_paths = fs::read_dir(root.join(".ai/decisions"))
            .map_err(|error| format!("list fixture decisions: {error}"))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.to_string_lossy().ends_with(".finalize.json"))
            .collect::<Vec<_>>();
        if finalize_paths.is_empty() {
            git(root, ["add", "."])?;
        } else {
            let mut args = vec!["add".to_owned()];
            args.extend(finalize_paths.iter().map(|path| {
                path.strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            }));
            git_owned(root, args)?;
        }
        git(root, ["commit", "-qm", "bind fixture finalization"])?;
    }
    Ok(())
}

fn build_merged_history(spec: &Value, root: &Path, phase: &str) -> Result<(), String> {
    git(root, ["checkout", "-qb", "codex/fixture"])?;
    write_text(root, "fixture-change.txt", "merged feature\n")?;
    git(root, ["add", "fixture-change.txt"])?;
    git(root, ["commit", "-qm", "fixture change"])?;
    let feature_head = git(root, ["rev-parse", "HEAD"])?;
    let release_item = spec["workItems"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item.get("terminalDecision").and_then(Value::as_str) == Some("finalize"))
        .ok_or_else(|| "merged fixture requires a finalize decision".to_owned())?;
    let work_item = string_field(release_item, "id")?;
    let receipt_path = root
        .join(".ai/decisions")
        .join(format!("{work_item}.finalize.json"));
    let mut receipt: Value = serde_json::from_slice(
        &fs::read(&receipt_path)
            .map_err(|error| format!("read fixture finalize receipt: {error}"))?,
    )
    .map_err(|error| format!("parse fixture finalize receipt: {error}"))?;
    receipt["branch"]["headRevision"] = json!(feature_head);
    receipt["pullRequest"]["headRevision"] = json!(feature_head);
    receipt["worktree"]["headRevision"] = json!(feature_head);
    if spec.get("mutation").and_then(Value::as_str) == Some("non_ancestor") {
        receipt["branch"]["headRevision"] = json!("f".repeat(40));
        receipt["pullRequest"]["headRevision"] = json!("f".repeat(40));
        receipt["worktree"]["headRevision"] = json!("f".repeat(40));
    }
    write_value(
        root,
        receipt_path.strip_prefix(root).unwrap_or(&receipt_path),
        &receipt,
    )?;
    git(
        root,
        [
            "add",
            format!(".ai/decisions/{work_item}.finalize.json").as_str(),
        ],
    )?;
    git(root, ["commit", "-qm", "bind fixture finalization"])?;
    git(root, ["checkout", "-q", "main"])?;
    git(
        root,
        ["merge", "--no-ff", "-m", "merge fixture", "codex/fixture"],
    )?;
    let tagged_head = git(root, ["rev-parse", "HEAD"])?;
    if phase == "release_tag" {
        git(root, ["tag", "v9.9.9", &tagged_head])?;
    }
    Ok(())
}

fn write_value(root: &Path, relative: impl AsRef<Path>, value: &Value) -> Result<(), String> {
    let mut contents = serde_json::to_vec_pretty(value)
        .map_err(|error| format!("serialize fixture JSON: {error}"))?;
    contents.push(b'\n');
    write_bytes(root, relative, &contents)
}

fn write_text(root: &Path, relative: impl AsRef<Path>, contents: &str) -> Result<(), String> {
    write_bytes(root, relative, contents.as_bytes())
}

fn write_bytes(root: &Path, relative: impl AsRef<Path>, contents: &[u8]) -> Result<(), String> {
    let path = root.join(relative);
    let parent = path
        .parent()
        .ok_or_else(|| "fixture file must have a parent".to_owned())?;
    fs::create_dir_all(parent).map_err(|error| format!("create fixture directory: {error}"))?;
    fs::write(path, contents).map_err(|error| format!("write fixture file: {error}"))
}

fn remove_file(path: impl AsRef<Path>, label: &str) -> Result<(), String> {
    fs::remove_file(path).map_err(|error| format!("remove {label}: {error}"))
}

fn git<const N: usize>(root: &Path, arguments: [&str; N]) -> Result<String, String> {
    git_owned(root, arguments.into_iter().map(str::to_owned).collect())
}

fn git_owned(root: &Path, arguments: Vec<String>) -> Result<String, String> {
    let output = Command::new("git")
        .args(&arguments)
        .current_dir(root)
        .output()
        .map_err(|error| format!("start git {:?}: {error}", arguments))?;
    ensure_success(&output, &arguments)?;
    String::from_utf8(output.stdout)
        .map(|value| value.trim().to_owned())
        .map_err(|error| format!("decode git output: {error}"))
}

fn ensure_success(output: &Output, arguments: &[String]) -> Result<(), String> {
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "git {:?} failed with {}: {}",
            arguments,
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

fn string_list<'a>(value: &'a Value, key: &str) -> Result<Vec<&'a str>, String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("fixture layout {key} must be an array"))?
        .iter()
        .map(|item| {
            item.as_str()
                .ok_or_else(|| format!("fixture layout {key} values must be strings"))
        })
        .collect()
}

fn string_field<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("fixture field {key} must be a string"))
}
