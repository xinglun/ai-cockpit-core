#[path = "pending_parity_copy.rs"]
mod pending_parity_copy;
use pending_parity_copy::copy_fixture_tree;

use super::{build_fixture, git, temporary_output_path, validate_fixture_inputs, write_text, write_value};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

const REGISTRY: &str = "docs/reference/pending-parity-registry.json";
const WORK_ITEM: &str = "WI-901-corrective-after-baseline";

pub(super) fn prepare(spec: &Path, layout: &Path, output: &Path, renderer: &Path) -> anyhow::Result<()> {
    validate_fixture_inputs(spec, layout).map_err(anyhow::Error::msg)?;
    let output = temporary_output_path(output).map_err(anyhow::Error::msg)?;
    build_fixture(spec, layout, &output).map_err(anyhow::Error::msg)?;
    append_history(&output, layout, renderer)?;
    for case in CASES {
        let destination = output.with_file_name(case);
        let destination = temporary_output_path(&destination).map_err(anyhow::Error::msg)?;
        copy_fixture_tree(&output, &destination)
            .map_err(|error| anyhow::anyhow!("copy fixture for {case}: {error}"))?;
        mutate(&destination, case)?;
    }
    Ok(())
}


const CASES: [&str; 22] = [
    "foreign-repository", "head-mismatch", "base-mismatch", "pull-request-mismatch",
    "unsafe-record-path", "parity-row-mismatch", "invalid-created-at", "unknown-field",
    "duplicate-entry", "duplicate-key", "missing-record", "symlink-record", "symlink-registry",
    "broken-symlink-registry", "foreign-contract", "runtime-mismatch", "active-target",
    "historical-target", "unrelated-append", "partial-parity-row", "default-branch",
    "registry-worktree-drift",
];

fn read_json(path: &Path) -> anyhow::Result<Value> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

fn commit<const N: usize>(repo: &Path, paths: [&str; N], message: &str) -> anyhow::Result<String> {
    super::git_owned(repo, ["add", "--"].into_iter().chain(paths).map(str::to_owned).collect())
        .map_err(anyhow::Error::msg)?;
    git(repo, ["commit", "-qm", message]).map_err(anyhow::Error::msg)?;
    git(repo, ["rev-parse", "HEAD"]).map_err(anyhow::Error::msg)
}

fn append_history(repo: &Path, layout: &Path, renderer: &Path) -> anyhow::Result<()> {
    anyhow::ensure!(
        read_json(&repo.join(REGISTRY))? == json!({"schemaVersion": 1, "entries": []}),
        "expected an empty pending parity registry"
    );
    let finalize_path = format!(".ai/decisions/{WORK_ITEM}.finalize.json");
    let project = read_json(&repo.join(".ai/project.json"))?;
    let mut finalize = read_json(&repo.join(&finalize_path))?;
    git(repo, ["reset", "--hard", "HEAD^"]).map_err(anyhow::Error::msg)?;
    let rendered = Command::new(renderer)
        .args(["__pending-parity-fixture-rows", "--fixture"])
        .arg(repo)
        .arg("--layout")
        .arg(layout)
        .args(["--short-id", "WI-901"])
        .output()?;
    anyhow::ensure!(rendered.status.success(), "fixture renderer: {}", String::from_utf8_lossy(&rendered.stderr));
    let documents: Vec<RenderedDocument> = serde_json::from_slice(&rendered.stdout)?;
    let expected_paths = [
        "docs/reference/reference-parity.md",
        "docs/reference/reference-parity.zh-CN.md",
        "docs/reference/reference-parity.ja.md",
    ];
    anyhow::ensure!(
        documents.iter().map(|document| document.path.as_str()).eq(expected_paths),
        "fixture renderer must return all three canonical parity documents in order"
    );
    let mut rows = Vec::new();
    for document in documents {
        write_text(repo, &document.path, &document.markdown).map_err(anyhow::Error::msg)?;
        rows.push(json!({"path": document.path, "row": document.row}));
    }
    let registered_head = commit(repo, ["docs/reference"], "prepare missing parity")?;
    for binding in ["branch", "pullRequest", "worktree"] {
        finalize[binding]["headRevision"] = json!(&registered_head);
    }
    write_value(repo, &finalize_path, &finalize).map_err(anyhow::Error::msg)?;
    let registry_base = commit(repo, [&finalize_path], "append canonical finalization")?;
    let registry = json!({
        "schemaVersion": 1,
        "entries": [{
            "baseRevision": finalize["pullRequest"]["baseRevision"],
            "createdAt": "2026-03-02T00:00:00Z",
            "expectedRecords": {
                "contract": format!(".ai/work-items/archive/{WORK_ITEM}.contract.json"),
                "finalize": finalize_path,
                "verification": format!(".ai/evidence/{WORK_ITEM}.verification.json")
            },
            "headRevision": registered_head,
            "parityRows": rows,
            "provider": "github",
            "pullRequest": {
                "number": finalize["pullRequest"]["number"],
                "url": finalize["pullRequest"]["url"],
            },
            "repositoryId": project["repositoryId"],
            "registryBaseRevision": registry_base,
            "state": "in_progress",
            "workItemId": WORK_ITEM
        }]
    });
    write_value(repo, REGISTRY, &registry).map_err(anyhow::Error::msg)?;
    commit(repo, [REGISTRY], "append pending registry")?;
    anyhow::ensure!(git(repo, ["rev-parse", "HEAD^"]).map_err(anyhow::Error::msg)? == registry_base);
    anyhow::ensure!(git(repo, ["rev-parse", "HEAD^^"]).map_err(anyhow::Error::msg)? == registered_head);
    Ok(())
}

#[derive(serde::Deserialize)]
struct RenderedDocument {
    path: String,
    row: String,
    markdown: String,
}

fn string(value: &Value) -> anyhow::Result<&str> {
    value.as_str().ok_or_else(|| anyhow::anyhow!("expected fixture string: {value}"))
}

#[cfg(unix)]
fn symlink(target: impl AsRef<Path>, link: impl AsRef<Path>) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn symlink(target: impl AsRef<Path>, link: impl AsRef<Path>) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file(target, link)
}

fn mutate(repo: &Path, case: &str) -> anyhow::Result<()> {
    let registry_path = repo.join(REGISTRY);
    let mut registry = read_json(&registry_path)?;
    let entry = &mut registry["entries"][0];
    let foreign = json!(format!("sha256:{}", "f".repeat(64)));
    let verification = repo.join(string(&entry["expectedRecords"]["verification"])?);
    let contract = repo.join(string(&entry["expectedRecords"]["contract"])?);
    let finalize = repo.join(string(&entry["expectedRecords"]["finalize"])?);
    match case {
        "foreign-repository" => entry["repositoryId"] = foreign,
        "head-mismatch" => {
            let parent = format!("{}^", string(&entry["headRevision"])?);
            entry["headRevision"] = json!(git(repo, ["rev-parse", &parent]).map_err(anyhow::Error::msg)?);
        }
        "base-mismatch" => entry["baseRevision"] = json!("f".repeat(40)),
        "pull-request-mismatch" => {
            let number = entry["pullRequest"]["number"].as_u64().ok_or_else(|| anyhow::anyhow!("missing fixture PR number"))?;
            entry["pullRequest"]["number"] = json!(number + 1);
            entry["pullRequest"]["url"] = json!("https://github.com/example/fixture/pull/1000");
        }
        "unsafe-record-path" => entry["expectedRecords"]["verification"] = json!("../foreign.json"),
        "parity-row-mismatch" => {
            let row = &mut entry["parityRows"][0]["row"];
            *row = json!(string(row)?.replacen("In progress", "Implemented", 1));
        }
        "invalid-created-at" => entry["createdAt"] = json!("not-an-rfc3339-timestamp"),
        "unknown-field" => entry["unexpected"] = json!(true),
        "duplicate-entry" => {
            let duplicate = entry.clone();
            registry["entries"].as_array_mut().unwrap().push(duplicate);
        }
        "duplicate-key" => {
            let encoded = serde_json::to_string_pretty(&registry)?;
            let prefix = encoded.strip_suffix('}').unwrap();
            fs::write(&registry_path, format!("{prefix},\n  \"schemaVersion\": 1\n}}\n"))?;
        }
        "missing-record" => fs::remove_file(verification)?,
        "symlink-record" => {
            fs::remove_file(&verification)?;
            symlink(repo.join(".ai/project.json"), verification)?;
        }
        "symlink-registry" | "broken-symlink-registry" => {
            fs::remove_file(&registry_path)?;
            let target = if case == "symlink-registry" { "reference-parity.md" } else { "missing-pending-registry.json" };
            symlink(target, &registry_path)?;
        }
        "foreign-contract" | "runtime-mismatch" => {
            let (path, field) = if case == "foreign-contract" {
                (&contract, "repositoryId")
            } else {
                (&verification, "runtimeDigest")
            };
            let mut record = read_json(path)?;
            record[field] = foreign;
            write_value(repo, path, &record).map_err(anyhow::Error::msg)?;
        }
        "active-target" | "historical-target" => {
            let archive = repo.join(".ai/work-items/archive");
            let active = repo.join(".ai/work-items/active");
            if case == "active-target" {
                fs::create_dir_all(&active)?;
                for suffix in ["contract", "summary"] {
                    let name = format!("{WORK_ITEM}.{suffix}.json");
                    fs::rename(archive.join(&name), active.join(name))?;
                }
            } else {
                let mut record = read_json(&contract)?;
                record["createdAt"] = json!("2025-01-01T00:00:00Z");
                write_value(repo, &contract, &record).map_err(anyhow::Error::msg)?;
                fs::remove_file(archive.join(format!("{WORK_ITEM}.summary.json")))?;
            }
            for suffix in ["archive", "outcome"] {
                fs::remove_file(archive.join(format!("{WORK_ITEM}.{suffix}.json")))?;
            }
            fs::remove_file(verification)?;
            fs::remove_file(finalize)?;
        }
        "unrelated-append" => fs::write(repo.join("unrelated.txt"), "not governance\n")?,
        "registry-worktree-drift" => {
            let mut bytes = fs::read(&registry_path)?;
            bytes.extend_from_slice(b"\n");
            fs::write(&registry_path, bytes)?;
            return Ok(());
        }
        "partial-parity-row" => {
            let parity = &entry["parityRows"][0];
            let path = repo.join(string(&parity["path"])?);
            let existing = fs::read_to_string(&path)?;
            fs::write(path, format!("{existing}{}\n", string(&parity["row"])?))?;
        }
        "default-branch" => {
            git(repo, ["checkout", "-q", "main"]).map_err(anyhow::Error::msg)?;
            git(repo, ["merge", "--no-ff", "-qm", "merge pending fixture", "codex/fixture"])
                .map_err(anyhow::Error::msg)?;
            return Ok(());
        }
        _ => anyhow::bail!("unknown fixture mutation: {case}"),
    }
    if !matches!(case, "duplicate-key" | "symlink-registry" | "broken-symlink-registry") {
        write_value(repo, REGISTRY, &registry).map_err(anyhow::Error::msg)?;
    }
    git(repo, ["add", "-A"]).map_err(anyhow::Error::msg)?;
    git(repo, ["commit", "-qm", &format!("mutate {case}")]).map_err(anyhow::Error::msg)?;
    Ok(())
}
