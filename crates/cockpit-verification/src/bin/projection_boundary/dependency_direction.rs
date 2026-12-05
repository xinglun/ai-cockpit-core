use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    path::Path,
    process::Command,
};

const FORBIDDEN_VERIFICATION_ADAPTERS: [&str; 4] = [
    "cockpit-cli",
    "cockpit-git",
    "cockpit-release",
    "cockpit-repository",
];
const CORE_PLATFORM_ADAPTERS: [&str; 11] = [
    "curl",
    "git2",
    "gix",
    "hyper",
    "isahc",
    "octocrab",
    "reqwest",
    "surf",
    "ureq",
    "windows",
    "windows-sys",
];

#[derive(Deserialize)]
struct WorkspaceMetadata {
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Dependency {
    name: String,
    kind: Option<String>,
}

pub(super) fn validate(repository: &Path) -> Result<(), String> {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .current_dir(repository)
        .args([
            "metadata",
            "--locked",
            "--offline",
            "--no-deps",
            "--format-version",
            "1",
        ])
        .output()
        .map_err(|error| format!("could not read Cargo workspace metadata: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "Cargo workspace metadata failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let metadata = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("invalid Cargo workspace metadata: {error}"))?;
    validate_metadata(&metadata)
}

fn validate_metadata(metadata: &WorkspaceMetadata) -> Result<(), String> {
    let graph: BTreeMap<_, BTreeSet<_>> = metadata
        .packages
        .iter()
        .map(|package| {
            let dependencies = package
                .dependencies
                .iter()
                .filter(|dependency| dependency.kind.as_deref() != Some("dev"))
                .map(|dependency| dependency.name.as_str())
                .collect();
            (package.name.as_str(), dependencies)
        })
        .collect();
    if graph.len() != metadata.packages.len() {
        return Err("Cargo workspace has duplicate package names".into());
    }

    for layer in ["cockpit-core", "cockpit-release", "cockpit-verification"] {
        if !graph.contains_key(layer) {
            return Err(format!("Cargo workspace is missing layer {layer}"));
        }
    }

    let mut errors = BTreeSet::new();
    for layer in ["cockpit-core", "cockpit-release"] {
        for &dependency in &graph[layer] {
            if graph.contains_key(dependency) {
                errors.insert(format!(
                    "{layer} -> {dependency}: layer must be independent"
                ));
            } else if layer == "cockpit-core" && CORE_PLATFORM_ADAPTERS.contains(&dependency) {
                errors.insert(format!(
                    "{layer} -> {dependency}: platform adapter belongs outside Core"
                ));
            }
        }
    }

    let mut visited = BTreeSet::new();
    let mut pending = vec!["cockpit-verification"];
    while let Some(from) = pending.pop() {
        if !visited.insert(from) {
            continue;
        }
        for &to in &graph[from] {
            if FORBIDDEN_VERIFICATION_ADAPTERS.contains(&to) {
                errors.insert(format!(
                    "{from} -> {to}: adapter is reachable from cockpit-verification"
                ));
            } else if graph.contains_key(to) {
                pending.push(to);
            }
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.into_iter().collect::<Vec<_>>().join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace(edges: &[(&str, &str, Option<&str>)]) -> WorkspaceMetadata {
        WorkspaceMetadata {
            packages: [
                "cockpit-core",
                "cockpit-release",
                "cockpit-verification",
                "cockpit-cli",
                "cockpit-repository",
                "cockpit-git",
                "new-domain-service",
            ]
            .map(|name| Package {
                name: name.into(),
                dependencies: edges
                    .iter()
                    .filter(|(from, _, _)| *from == name)
                    .map(|(_, to, kind)| Dependency {
                        name: (*to).into(),
                        kind: kind.map(str::to_owned),
                    })
                    .collect(),
            })
            .into(),
        }
    }

    #[test]
    fn allows_inward_dependencies_and_test_support() {
        let metadata = workspace(&[
            ("cockpit-cli", "cockpit-verification", None),
            ("cockpit-verification", "new-domain-service", None),
            ("new-domain-service", "cockpit-core", None),
            ("cockpit-release", "cockpit-git", Some("dev")),
            ("cockpit-core", "serde", None),
        ]);
        assert_eq!(validate_metadata(&metadata), Ok(()));
    }

    #[test]
    fn rejects_reverse_edges_and_core_platform_dependencies_with_edge_names() {
        let metadata = workspace(&[
            ("cockpit-core", "cockpit-git", None),
            ("cockpit-core", "octocrab", Some("build")),
            ("cockpit-release", "cockpit-core", None),
            ("cockpit-verification", "cockpit-cli", None),
            ("cockpit-verification", "new-domain-service", None),
            ("new-domain-service", "cockpit-repository", None),
        ]);
        let error = validate_metadata(&metadata).unwrap_err();
        for edge in [
            "cockpit-core -> cockpit-git",
            "cockpit-core -> octocrab",
            "cockpit-release -> cockpit-core",
            "cockpit-verification -> cockpit-cli",
            "new-domain-service -> cockpit-repository",
        ] {
            assert!(error.contains(edge), "missing {edge}: {error}");
        }
    }

    #[test]
    fn rejects_missing_layers() {
        let mut metadata = workspace(&[]);
        metadata
            .packages
            .retain(|package| package.name != "cockpit-core");
        assert_eq!(
            validate_metadata(&metadata),
            Err("Cargo workspace is missing layer cockpit-core".into())
        );
    }
}
