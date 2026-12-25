use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub(super) struct TestGroup {
    pub(super) id: String,
    pub(super) package: String,
    pub(super) kind: String,
    pub(super) name: String,
    pub(super) args: Vec<String>,
}

pub(super) struct TargetPlan {
    pub(super) packages: Vec<String>,
    pub(super) groups: Vec<TestGroup>,
    pub(super) inventory: Vec<Value>,
    pub(super) metadata_digest: String,
    pub(super) complete: bool,
}

pub(super) fn plan_targets(
    repository: &Path,
    metadata: &Value,
    current: &Value,
    metadata_bytes: &[u8],
) -> Result<TargetPlan> {
    let packages = metadata["packages"]
        .as_array()
        .context("Cargo metadata lacks a package array")?;
    let current_packages = current["packages"]
        .as_array()
        .context("current Cargo metadata lacks a package array")?;
    let current_members = current["workspace_members"]
        .as_array()
        .context("current Cargo metadata lacks workspace members")?
        .iter()
        .filter_map(Value::as_str)
        .collect::<BTreeSet<_>>();
    let current_by_id = current_packages
        .iter()
        .filter_map(|package| package["id"].as_str().map(|id| (id, package)))
        .collect::<BTreeMap<_, _>>();
    let mut local = BTreeMap::new();
    for package in packages {
        if !package.get("source").is_none_or(Value::is_null) {
            continue;
        }
        let name = package["name"]
            .as_str()
            .context("local Cargo package name is missing")?;
        if !valid_package_name(name) || local.insert(name.to_string(), package).is_some() {
            bail!("local Cargo package names are invalid or duplicated")
        }
        let id = package["id"]
            .as_str()
            .context("Cargo package identity is missing")?;
        let current_package = current_by_id
            .get(id)
            .context("package metadata is stale or not in the current workspace")?;
        if !current_members.contains(id) || *current_package != package {
            bail!("package metadata is stale or does not match the current workspace inventory")
        }
        validate_package_manifest(repository, package)?;
    }
    if local.is_empty() {
        bail!("Cargo metadata contains no workspace packages")
    }
    let mut groups = Vec::new();
    let mut inventory = Vec::new();
    let mut packages_out = Vec::new();
    for (package_name, package) in local {
        packages_out.push(package_name.clone());
        let targets = package["targets"]
            .as_array()
            .filter(|targets| !targets.is_empty())
            .context("fresh coverage requires the complete metadata target inventory")?;
        let mut seen = BTreeSet::new();
        let mut package_groups = Vec::new();
        for target in targets {
            let kinds = target["kind"]
                .as_array()
                .filter(|kinds| !kinds.is_empty())
                .context("metadata target kinds are invalid")?;
            let kinds = kinds
                .iter()
                .map(|kind| {
                    kind.as_str()
                        .context("metadata target kind is not a string")
                })
                .collect::<Result<Vec<_>>>()?;
            let name = target["name"]
                .as_str()
                .filter(|name| valid_target_name(name))
                .context("metadata target name is invalid")?;
            let tested = target["test"]
                .as_bool()
                .context("metadata target test flag is invalid")?;
            let required_features = target
                .get("required-features")
                .map(|features| {
                    features
                        .as_array()
                        .context("metadata target feature list is malformed")
                })
                .transpose()?
                .cloned()
                .unwrap_or_default();
            let kind = classify_target(&kinds)?;
            let named_process_helper = package_name == "cockpit-verification"
                && name == "cockpit-verification-process-fixture";
            let test_helper = named_process_helper
                && reviewed_test_helper(repository, package, target, &kind, &required_features);
            if (named_process_helper || !required_features.is_empty()) && !test_helper {
                bail!("required-feature target selection cannot be proven from no-deps metadata")
            }
            if !seen.insert((kind.clone(), name.to_string()))
                || (kind == "lib" && seen.iter().filter(|(found, _)| found == "lib").count() > 1)
            {
                bail!("metadata target inventory has duplicate targets")
            }
            let mut selected = kind != "custom-build" && !test_helper;
            let mut reason = if selected {
                "explicit_all_targets_selection"
            } else if test_helper {
                "cargo_test_helper_dependency"
            } else {
                "cargo_build_dependency"
            };
            if (kind == "test" || kind == "bench") && !tested {
                selected = bench_enabled(package, &kind, name, tested)?;
                if !selected {
                    reason = "test_and_bench_disabled";
                }
            }
            let mut inventory_row = json!({
                "package": package_name,
                "kind": kind,
                "name": name,
                "test": tested,
                "selected": selected,
                "reason": reason,
            });
            if test_helper {
                inventory_row["buildDependencyOf"] =
                    json!(format!("{package_name}/test/execution"));
            }
            inventory.push(inventory_row);
            if selected {
                let args = if kind == "lib" {
                    vec!["--lib".to_string()]
                } else {
                    vec![format!("--{kind}"), name.to_string()]
                };
                package_groups.push(TestGroup {
                    id: format!("{package_name}/{kind}/{name}"),
                    package: package_name.clone(),
                    kind,
                    name: name.to_string(),
                    args,
                });
            }
        }
        if package_groups.is_empty() {
            bail!("package has no selected test groups; empty coverage cannot pass")
        }
        package_groups.sort_by_key(|group| (target_rank(&group.kind), group.name.clone()));
        groups.extend(package_groups);
    }
    packages_out.sort();
    inventory.sort_by(|left, right| {
        left["package"]
            .as_str()
            .cmp(&right["package"].as_str())
            .then_with(|| left["kind"].as_str().cmp(&right["kind"].as_str()))
            .then_with(|| left["name"].as_str().cmp(&right["name"].as_str()))
    });
    let complete = packages_out.len() == current_members.len();
    let digest = Sha256::digest(metadata_bytes);
    Ok(TargetPlan {
        packages: packages_out,
        groups,
        inventory,
        metadata_digest: format!("sha256:{digest:x}"),
        complete,
    })
}

fn reviewed_test_helper(
    repository: &Path,
    package: &Value,
    target: &Value,
    kind: &str,
    required: &[Value],
) -> bool {
    const FEATURE: &str = "test-support";
    const PACKAGE: &str = "cockpit-verification";
    let package_root = repository.join("crates").join(PACKAGE);
    let path_is = |field: &Value, expected: &Path| {
        fs::symlink_metadata(expected).is_ok_and(|metadata| metadata.file_type().is_file())
            && field
                .as_str()
                .and_then(|path| Path::new(path).canonicalize().ok())
                .zip(expected.canonicalize().ok())
                .is_some_and(|(observed, expected)| {
                    observed == expected && observed.starts_with(&package_root)
                })
    };
    let feature_bound = package["dependencies"]
        .as_array()
        .is_some_and(|dependencies| {
            dependencies.iter().any(|dependency| {
                dependency["name"] == PACKAGE
                    && dependency["kind"] == "dev"
                    && dependency["rename"].is_null()
                    && dependency["target"].is_null()
                    && dependency["source"].is_null()
                    && dependency["optional"] == false
                    && dependency["features"] == json!([FEATURE])
                    && dependency["path"]
                        .as_str()
                        .and_then(|path| Path::new(path).canonicalize().ok())
                        .is_some_and(|path| path == package_root)
            })
        });
    let integration_present = package["targets"].as_array().is_some_and(|targets| {
        targets.iter().any(|test| {
            test["name"] == "execution"
                && test["kind"] == json!(["test"])
                && test["test"] == true
                && path_is(&test["src_path"], &package_root.join("tests/execution.rs"))
        })
    });
    kind == "bin"
        && target["test"] == false
        && target["doctest"] == false
        && required.len() == 1
        && required[0] == FEATURE
        && package["features"][FEATURE]
            .as_array()
            .is_some_and(Vec::is_empty)
        && path_is(&package["manifest_path"], &package_root.join("Cargo.toml"))
        && path_is(
            &target["src_path"],
            &package_root.join("tests/fixtures/verification_process.rs"),
        )
        && feature_bound
        && integration_present
}

fn validate_package_manifest(repository: &Path, package: &Value) -> Result<()> {
    workspace_member_root(repository, package).map(drop)
}

pub(super) fn workspace_member_root(repository: &Path, package: &Value) -> Result<PathBuf> {
    let manifest = package["manifest_path"]
        .as_str()
        .map(Path::new)
        .filter(|path| {
            path.is_absolute() && path.file_name().is_some_and(|name| name == "Cargo.toml")
        })
        .context("workspace member manifest is missing or malformed")?;
    let path = manifest;
    let metadata = fs::symlink_metadata(path).context("inspect workspace member manifest")?;
    if !metadata.file_type().is_file() {
        bail!("workspace member manifest is not a regular file")
    }
    let resolved = path
        .canonicalize()
        .context("resolve workspace member manifest")?;
    let parent = resolved
        .parent()
        .context("workspace member package root is missing")?;
    if !parent.starts_with(repository) {
        bail!("workspace member escapes repository")
    }
    Ok(parent.to_path_buf())
}

fn bench_enabled(package: &Value, kind: &str, name: &str, tested: bool) -> Result<bool> {
    let manifest = PathBuf::from(
        package["manifest_path"]
            .as_str()
            .context("test=false target requires a regular Cargo.toml")?,
    );
    let text = fs::read_to_string(&manifest).context("read target selection from Cargo.toml")?;
    let manifest: toml::Value =
        toml::from_str(&text).context("parse target selection from Cargo.toml")?;
    let entries = manifest
        .get(kind)
        .and_then(toml::Value::as_array)
        .context("target bench selection has malformed declarations")?;
    let matches = entries
        .iter()
        .filter(|entry| entry.get("name").and_then(toml::Value::as_str) == Some(name))
        .collect::<Vec<_>>();
    if matches.len() > 1 {
        bail!("target bench selection has duplicate declarations")
    }
    let entry = matches.first().copied();
    let manifest_test = match entry.and_then(|entry| entry.get("test")) {
        Some(value) => value
            .as_bool()
            .context("target test/bench flags are malformed")?,
        None => kind == "test",
    };
    let bench = match entry.and_then(|entry| entry.get("bench")) {
        Some(value) => value
            .as_bool()
            .context("target test/bench flags are malformed")?,
        None => kind == "bench",
    };
    if manifest_test != tested {
        bail!("target test/bench flags disagree with metadata or are malformed")
    }
    Ok(bench)
}

fn classify_target(kinds: &[&str]) -> Result<String> {
    let lib_kinds = ["lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"];
    if kinds.iter().all(|kind| lib_kinds.contains(kind)) {
        return Ok("lib".into());
    }
    if kinds.len() == 1 && ["bin", "test", "example", "bench", "custom-build"].contains(&kinds[0]) {
        return Ok(kinds[0].into());
    }
    bail!("metadata has an unsupported target kind")
}

fn target_rank(kind: &str) -> u8 {
    match kind {
        "lib" => 0,
        "bin" => 1,
        "test" => 2,
        "example" => 3,
        "bench" => 4,
        _ => 5,
    }
}

pub(super) fn valid_package_name(value: &str) -> bool {
    let mut chars = value.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric() || first == '_')
        && chars.all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        })
}

pub(super) fn valid_target_name(value: &str) -> bool {
    let mut chars = value.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric() || first == '_')
        && chars.all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.')
        })
}
