use super::target_plan::workspace_member_root;
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PackageSelection {
    roots: BTreeMap<String, String>,
    reverse: BTreeMap<String, Vec<String>>,
    changed_paths: Vec<Value>,
}

#[derive(serde::Serialize)]
#[serde(tag = "choice", rename_all = "snake_case")]
pub(super) enum DevelopmentPackageChoice {
    Full,
    Subset { plan: Value },
    Fallback { diagnostic: String },
}

pub(super) fn development_package_choice(plan: Result<Value>) -> Result<DevelopmentPackageChoice> {
    match plan {
        Ok(plan) if strict_subset_members(&plan)?.is_some() => {
            Ok(DevelopmentPackageChoice::Subset { plan })
        }
        Ok(_) => Ok(DevelopmentPackageChoice::Full),
        Err(error) => Ok(DevelopmentPackageChoice::Fallback {
            diagnostic: error.to_string(),
        }),
    }
}

type PackageLists<'a> = (&'a [Value], &'a [Value]);

pub(super) fn strict_subset_members(plan: &Value) -> Result<Option<PackageLists<'_>>> {
    let selected = plan["selectedPackages"]
        .as_array()
        .context("missing selected packages")?;
    let all = plan["allPackages"]
        .as_array()
        .context("missing workspace packages")?;
    Ok(
        (plan["mode"] == "incremental" && selected.len() < all.len())
            .then_some((selected.as_slice(), all.as_slice())),
    )
}

pub(super) fn select_affected_members(selection: PackageSelection) -> Result<BTreeSet<String>> {
    if selection.roots.is_empty()
        || !selection.roots.keys().eq(selection.reverse.keys())
        || selection
            .reverse
            .values()
            .flatten()
            .any(|member| !selection.roots.contains_key(member))
    {
        bail!("workspace dependency declarations are incomplete");
    }
    let roots = selection
        .roots
        .iter()
        .map(|(member, root)| (member, format!("{root}/")))
        .collect::<Vec<_>>();
    let mut affected = BTreeSet::new();
    for item in selection.changed_paths {
        if !matches!(item["kind"].as_str(), Some("added" | "modified")) {
            bail!("changed path kind is ambiguous");
        }
        let path = item["path"]
            .as_str()
            .filter(|path| {
                !path.starts_with('/')
                    && !Path::new(path)
                        .components()
                        .any(|part| part == std::path::Component::ParentDir)
            })
            .context("changed path is unsafe")?;
        let mut owners = roots.iter().filter(|(_, root)| path.starts_with(root));
        let owner = owners
            .next()
            .filter(|_| owners.next().is_none())
            .with_context(|| format!("changed path has no unique workspace owner: {path}"))?;
        affected.insert(owner.0.clone());
    }
    if affected.is_empty() {
        bail!("empty workspace change set");
    }
    let mut pending = affected.iter().cloned().collect::<Vec<_>>();
    while let Some(member) = pending.pop() {
        for dependent in &selection.reverse[&member] {
            if affected.insert(dependent.clone()) {
                pending.push(dependent.clone());
            }
        }
    }
    Ok(affected)
}

pub(super) fn workspace_impact_plan_from_metadata(
    repo: &Path,
    impact: &Value,
    bytes: &str,
) -> Result<Value> {
    let metadata: Value =
        serde_json::from_str(bytes).map_err(|_| anyhow::anyhow!("Cargo metadata is not JSON"))?;
    let inventory_error = "workspace member inventory is incomplete";
    let members = metadata["workspace_members"]
        .as_array()
        .context(inventory_error)?;
    let packages = metadata["packages"].as_array().context(inventory_error)?;
    let mut all_names = packages
        .iter()
        .filter(|package| members.contains(&package["id"]))
        .map(|package| package["name"].as_str().context(inventory_error))
        .collect::<Result<Vec<_>>>()?;
    if all_names.len() != members.len() {
        bail!("{inventory_error}");
    }
    all_names.sort_unstable();
    let selected = if impact["mode"] == "incremental" {
        impact
            .get("changedPaths")
            .context("'changedPaths'")
            .and_then(|changed| {
                workspace_impact_selection(repo, &metadata, members, packages, changed)
            })
    } else {
        Err(anyhow::anyhow!("gate impact route is not incremental"))
    };
    let (mode, reason, names) = match selected {
        Ok(names) => (
            "incremental",
            "reverse closure of all declared and resolved dependency kinds".into(),
            names,
        ),
        Err(error) => (
            "full",
            error.to_string(),
            all_names.iter().map(|name| (*name).to_owned()).collect(),
        ),
    };
    Ok(json!({
        "schemaVersion":1, "coverage":"development_partial", "mode":mode, "reason":reason,
        "metadataDigest":format!("sha256:{:x}", Sha256::digest(bytes.as_bytes())),
        "impactReceiptDigest":impact["receiptDigest"],
        "selectedPackages":names, "allPackages":all_names,
    }))
}

fn workspace_impact_selection(
    repo: &Path,
    metadata: &Value,
    members: &[Value],
    packages: &[Value],
    changed: &Value,
) -> Result<Vec<String>> {
    let resolve = metadata["resolve"]
        .as_object()
        .context("Cargo metadata lacks a complete workspace and resolve graph")?;
    let member_ids = members
        .iter()
        .map(|id| {
            id.as_str()
                .context("Cargo package identities are incomplete")
        })
        .collect::<Result<Vec<_>>>()?;
    if member_ids.is_empty() || member_ids.iter().collect::<BTreeSet<_>>().len() != members.len() {
        bail!("workspace member identities are missing or duplicated");
    }
    let by_id = indexed_package_values(packages, "Cargo package identities are incomplete")?;
    let mut roots = BTreeMap::new();
    let mut names = BTreeMap::new();
    for id in &member_ids {
        let pkg = by_id
            .get(id)
            .context("Cargo package identities are incomplete")?;
        let root = workspace_member_root(repo, pkg)?;
        let relative = root
            .strip_prefix(repo)?
            .to_str()
            .context("workspace member escapes repository")?
            .replace(std::path::MAIN_SEPARATOR, "/");
        roots.insert(
            (*id).to_owned(),
            if relative.is_empty() {
                ".".to_owned()
            } else {
                relative
            },
        );
    }
    if roots.values().collect::<BTreeSet<_>>().len() != roots.len() {
        bail!("workspace member roots overlap");
    }
    for id in &member_ids {
        let name = by_id[id]["name"]
            .as_str()
            .filter(|name| !name.is_empty())
            .context("workspace member names are invalid or duplicated")?;
        names.insert(*id, name);
    }
    if names.values().collect::<BTreeSet<_>>().len() != names.len() {
        bail!("workspace member names are invalid or duplicated");
    }
    let nodes = resolve
        .get("nodes")
        .and_then(Value::as_array)
        .context("Cargo resolve nodes are missing")?;
    let by_node = indexed_package_values(nodes, "workspace resolve nodes are incomplete")?;
    let mut reverse = member_ids
        .iter()
        .map(|id| ((*id).to_owned(), Vec::new()))
        .collect::<BTreeMap<_, _>>();
    for id in member_ids {
        let node = by_node
            .get(id)
            .context("workspace resolve nodes are incomplete")?;
        add_impact_edges(repo, id, by_id[id], node, &roots, &mut reverse)?;
    }
    let changed_paths = changed
        .as_array()
        .context(if changed.is_null() {
            "'changedPaths'"
        } else {
            "changed path kind is ambiguous"
        })?
        .clone();
    let affected = select_affected_members(PackageSelection {
        roots,
        reverse,
        changed_paths,
    })?;
    let mut selected = affected
        .into_iter()
        .map(|id| names[id.as_str()].to_owned())
        .collect::<Vec<_>>();
    selected.sort_unstable();
    Ok(selected)
}

fn indexed_package_values<'a>(
    values: &'a [Value],
    diagnostic: &str,
) -> Result<BTreeMap<&'a str, &'a Value>> {
    let indexed = values
        .iter()
        .filter_map(|value| Some((value["id"].as_str()?, value)))
        .collect::<BTreeMap<_, _>>();
    if indexed.len() != values.len() {
        bail!("{diagnostic}");
    }
    Ok(indexed)
}

fn known_dependency_kind(kind: &Value) -> bool {
    kind.is_null() || matches!(kind.as_str(), Some("dev" | "build" | "normal"))
}

fn add_impact_edges(
    repo: &Path,
    member: &str,
    package: &Value,
    node: &Value,
    roots: &BTreeMap<String, String>,
    reverse: &mut BTreeMap<String, Vec<String>>,
) -> Result<()> {
    let incomplete = "workspace dependency declarations are incomplete";
    let deps = node["deps"].as_array().context(incomplete)?;
    let resolved = node["dependencies"].as_array().context(incomplete)?;
    let declared = package["dependencies"].as_array().context(incomplete)?;
    let mut ids = BTreeSet::new();
    for dep in deps {
        let id = dep["pkg"]
            .as_str()
            .context("resolved dependency is malformed")?;
        let kinds = dep["dep_kinds"]
            .as_array()
            .filter(|kinds| !kinds.is_empty())
            .context("dependency kind or target is unknown")?;
        if kinds
            .iter()
            .any(|kind| !kind.is_object() || !known_dependency_kind(&kind["kind"]))
        {
            bail!("dependency kind or target is unknown");
        }
        if kinds
            .iter()
            .any(|kind| !kind["target"].is_null() && !kind["target"].is_string())
        {
            bail!("dependency target expression is malformed");
        }
        ids.insert(id);
        if let Some(users) = reverse.get_mut(id) {
            users.push(member.to_owned());
        }
    }
    let resolved_ids = resolved
        .iter()
        .map(|dep| {
            dep.as_str()
                .context("resolved dependency identities disagree")
        })
        .collect::<Result<BTreeSet<_>>>()?;
    if ids != resolved_ids {
        bail!("resolved dependency identities disagree");
    }
    for dep in declared {
        if !dep.is_object() || !known_dependency_kind(&dep["kind"]) {
            bail!("declared dependency is malformed");
        }
        if dep["path"].is_null() {
            if dep["source"].is_null() {
                bail!("unresolved local dependency path");
            }
            continue;
        }
        let path = Path::new(
            dep["path"]
                .as_str()
                .context("declared path dependency is malformed")?,
        );
        let canonical = path
            .canonicalize()
            .context("path dependency escapes repository")?;
        let relative = canonical
            .strip_prefix(repo)
            .context("path dependency escapes repository")?;
        for (id, root) in roots {
            if relative == Path::new(root) || (relative.as_os_str().is_empty() && root == ".") {
                reverse
                    .get_mut(id)
                    .context(incomplete)?
                    .push(member.to_owned());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod workspace_impact_selection_tests {
    use super::workspace_impact_selection;
    use serde_json::{Value, json};
    use std::{fs, path::Path};

    fn workspace_metadata(root: &Path) -> Value {
        let names = ["a", "b", "c", "unrelated"];
        let mut packages = Vec::new();
        let mut nodes = Vec::new();
        for name in names {
            let root = root.join("crates").join(name);
            fs::create_dir_all(&root).unwrap();
            let manifest = root.join("Cargo.toml");
            fs::write(&manifest, "").unwrap();
            packages.push(json!({
                "id": name, "name": name, "manifest_path": manifest, "dependencies": []
            }));
            nodes.push(json!({"id": name, "deps": [], "dependencies": []}));
        }
        packages[1]["dependencies"] = json!([{
            "path": root.join("crates/a"), "kind": "build", "target": "cfg(windows)"
        }]);
        packages[2]["dependencies"] = json!([{
            "path": root.join("crates/b"), "kind": "dev", "optional": true
        }]);
        nodes[1]["deps"] = json!([{
            "pkg": "a", "dep_kinds": [{"kind": "build", "target": "cfg(windows)"}]
        }]);
        nodes[1]["dependencies"] = json!(["a"]);
        json!({"packages": packages, "workspace_members": names, "resolve": {"nodes": nodes}})
    }

    fn selection(root: &Path, metadata: &Value, path: &str) -> anyhow::Result<Vec<String>> {
        workspace_impact_selection(
            root,
            metadata,
            metadata["workspace_members"].as_array().unwrap(),
            metadata["packages"].as_array().unwrap(),
            &json!([{"path": path, "kind": "modified"}]),
        )
    }

    #[test]
    fn includes_target_build_and_unresolved_optional_dev_dependents() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let metadata = workspace_metadata(&root);
        assert_eq!(
            selection(&root, &metadata, "crates/a/src/lib.rs").unwrap(),
            ["a", "b", "c"]
        );
        assert_eq!(
            selection(&root, &metadata, "crates/unrelated/src/lib.rs").unwrap(),
            ["unrelated"]
        );
    }

    #[test]
    fn rejects_malformed_graphs_instead_of_returning_a_smaller_selection() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let mut unknown_kind = workspace_metadata(&root);
        let mut malformed_target = unknown_kind.clone();
        let mut missing_node = unknown_kind.clone();
        let mut inconsistent_ids = unknown_kind.clone();
        unknown_kind["resolve"]["nodes"][1]["deps"][0]["dep_kinds"][0]["kind"] = json!("unknown");
        malformed_target["resolve"]["nodes"][1]["deps"][0]["dep_kinds"][0]["target"] = json!([]);
        missing_node["resolve"]["nodes"]
            .as_array_mut()
            .unwrap()
            .pop();
        inconsistent_ids["resolve"]["nodes"][1]["dependencies"] = json!(["unrelated"]);
        for (metadata, diagnostic) in [
            (unknown_kind, "dependency kind or target is unknown"),
            (
                malformed_target,
                "dependency target expression is malformed",
            ),
            (missing_node, "workspace resolve nodes are incomplete"),
            (inconsistent_ids, "resolved dependency identities disagree"),
        ] {
            let error = selection(&root, &metadata, "crates/a/src/lib.rs").unwrap_err();
            assert_eq!(error.to_string(), diagnostic);
        }
    }
}

pub(super) fn bounded_development_package_shards(
    package_group_counts: BTreeMap<String, usize>,
) -> Vec<Vec<String>> {
    const MAX_SHARDS: usize = 3;
    let mut packages = package_group_counts.into_iter().collect::<Vec<_>>();
    packages.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
    let mut shards = vec![(0_usize, Vec::new()); packages.len().min(MAX_SHARDS)];
    for (name, group_count) in packages {
        let Some((_, (weight, members))) = shards
            .iter_mut()
            .enumerate()
            .min_by_key(|(index, (weight, members))| (*weight, members.len(), *index))
        else {
            break;
        };
        *weight = weight.saturating_add(group_count);
        members.push(name);
    }
    shards
        .into_iter()
        .map(|(_, mut members)| {
            members.sort_unstable();
            members
        })
        .collect()
}

#[cfg(test)]
#[test]
fn bounded_development_package_shards_preserve_exact_members() {
    let input = BTreeMap::from([
        ("alpha".to_owned(), 109),
        ("beta".to_owned(), 66),
        ("delta".to_owned(), 32),
        ("epsilon".to_owned(), 11),
        ("gamma".to_owned(), 42),
        ("zeta".to_owned(), 0),
    ]);
    let shards = bounded_development_package_shards(input.clone());
    assert_eq!(
        shards,
        [
            vec!["alpha"],
            vec!["beta", "epsilon"],
            vec!["delta", "gamma", "zeta"]
        ]
    );
    let flattened = shards.iter().flatten().collect::<Vec<_>>();
    assert_eq!(flattened.len(), input.len());
    assert_eq!(
        flattened.into_iter().collect::<BTreeSet<_>>(),
        input.keys().collect()
    );
    assert_eq!(
        bounded_development_package_shards(BTreeMap::from([("one".into(), 1)])),
        [vec!["one"]]
    );
    assert!(bounded_development_package_shards(BTreeMap::new()).is_empty());
}
