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
const PRESENTATION_DEPENDENCIES: [&str; 4] =
    ["cockpit-interface", "clap", "clap_builder", "clap_derive"];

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
    let output = Command::new(&cargo)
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
    validate_metadata(&metadata)?;
    let output = Command::new(cargo)
        .current_dir(repository)
        .args([
            "tree",
            "--locked",
            "--offline",
            "--package",
            "cockpit-protocol",
            "--edges",
            "normal,build",
            "--target",
            "all",
            "--prefix",
            "none",
            "--format",
            "{p}",
        ])
        .output()
        .map_err(|error| format!("could not read Cargo protocol dependency tree: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "Cargo protocol dependency tree failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let tree = std::str::from_utf8(&output.stdout)
        .map_err(|error| format!("invalid Cargo protocol dependency tree: {error}"))?;
    validate_protocol_dependency_tree(tree)
}

fn validate_protocol_dependency_tree(tree: &str) -> Result<(), String> {
    let mut names = tree
        .lines()
        .filter_map(|line| line.split_whitespace().next());
    if names.next() != Some("cockpit-protocol") {
        return Err("Cargo protocol dependency tree is missing its root".into());
    }
    let forbidden: BTreeSet<_> = names
        .filter(|name| PRESENTATION_DEPENDENCIES.contains(name))
        .collect();
    if forbidden.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "presentation dependencies are reachable from cockpit-protocol: {}",
            forbidden.into_iter().collect::<Vec<_>>().join(", ")
        ))
    }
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

    for layer in [
        "cockpit-core",
        "cockpit-release",
        "cockpit-verification",
        "cockpit-protocol",
    ] {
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
            } else if layer == "cockpit-core" && PRESENTATION_DEPENDENCIES.contains(&dependency) {
                errors.insert(format!(
                    "{layer} -> {dependency}: presentation dependency belongs outside Core"
                ));
            }
        }
    }

    for &dependency in &graph["cockpit-protocol"] {
        if PRESENTATION_DEPENDENCIES.contains(&dependency)
            || (graph.contains_key(dependency) && dependency != "cockpit-core")
        {
            errors.insert(format!(
                "cockpit-protocol -> {dependency}: protocol may only depend on Core within the workspace and must not depend on presentation"
            ));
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
                "cockpit-protocol",
                "cockpit-interface",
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
    fn protocol_allows_core_and_test_dependencies_without_pull_from_presentation() {
        let metadata = workspace(&[
            ("cockpit-protocol", "cockpit-core", None),
            ("cockpit-protocol", "serde", None),
            ("cockpit-protocol", "clap", Some("dev")),
            ("cockpit-protocol", "cockpit-interface", Some("dev")),
            ("cockpit-interface", "cockpit-protocol", None),
            ("cockpit-interface", "clap", None),
        ]);
        assert_eq!(validate_metadata(&metadata), Ok(()));
    }

    #[test]
    fn protocol_rejects_normal_and_build_edges_to_adapters_and_clap() {
        for kind in [None, Some("build")] {
            for (edges, witness) in [
                (
                    vec![("cockpit-protocol", "cockpit-interface", kind)],
                    "cockpit-protocol -> cockpit-interface",
                ),
                (
                    vec![("cockpit-protocol", "clap", kind)],
                    "cockpit-protocol -> clap",
                ),
                (
                    vec![
                        ("cockpit-protocol", "new-domain-service", kind),
                        ("new-domain-service", "cockpit-interface", None),
                    ],
                    "cockpit-protocol -> new-domain-service",
                ),
                (
                    vec![
                        ("cockpit-protocol", "cockpit-core", None),
                        ("cockpit-core", "clap", kind),
                    ],
                    "cockpit-core -> clap",
                ),
            ] {
                let error = validate_metadata(&workspace(&edges)).unwrap_err();
                assert!(error.contains(witness), "missing {witness}: {error}");
            }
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

    #[test]
    fn resolved_protocol_graph_checks_outer_packages_without_parsing_tree_glyphs() {
        assert_eq!(
            validate_protocol_dependency_tree("cockpit-protocol v2.0.2 (/repo)\nserde v1.0.0\n"),
            Ok(())
        );
        assert!(
            validate_protocol_dependency_tree(
                "cockpit-protocol v2.0.2 (/repo)\nexternal-wrapper v1.0.0\nclap_builder v4.0.0 (*)\n"
            )
            .unwrap_err()
            .contains("clap_builder")
        );
        assert!(validate_protocol_dependency_tree("").is_err());
    }

    #[test]
    fn cargo_workspace_rejects_real_protocol_normal_and_build_dependencies() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let packages = [
            "cockpit-core",
            "cockpit-protocol",
            "cockpit-interface",
            "cockpit-release",
            "cockpit-verification",
        ];
        std::fs::write(
            root.join("Cargo.toml"),
            format!(
                "[workspace]\nresolver=\"3\"\nmembers={packages:?}\nexclude=[\"external-wrapper\",\"clap\"]\n"
            ),
        )
        .unwrap();
        for name in packages.into_iter().chain(["external-wrapper", "clap"]) {
            let path = root.join(name);
            std::fs::create_dir_all(path.join("src")).unwrap();
            std::fs::write(path.join("src/lib.rs"), "").unwrap();
            std::fs::write(
                path.join("Cargo.toml"),
                format!("[package]\nname=\"{name}\"\nversion=\"0.0.0\"\nedition=\"2024\"\n"),
            )
            .unwrap();
        }
        let manifest = root.join("cockpit-protocol/Cargo.toml");
        let base = std::fs::read_to_string(&manifest).unwrap();
        let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let lock_fixture = || {
            let lock = Command::new(&cargo)
                .current_dir(root)
                .args(["generate-lockfile", "--offline"])
                .output()
                .unwrap();
            assert!(
                lock.status.success(),
                "{}",
                String::from_utf8_lossy(&lock.stderr)
            );
        };
        for section in ["dependencies", "build-dependencies"] {
            std::fs::write(
                &manifest,
                format!("{base}[{section}]\ncockpit-interface={{path=\"../cockpit-interface\"}}\n"),
            )
            .unwrap();
            lock_fixture();
            let failure = validate(root).unwrap_err();
            assert!(
                failure.contains("cockpit-protocol -> cockpit-interface"),
                "{section}: {failure}"
            );
        }

        std::fs::write(
            &manifest,
            format!(
                "{base}[target.'cfg(windows)'.build-dependencies]\nexternal-wrapper={{path=\"../external-wrapper\"}}\n"
            ),
        )
        .unwrap();
        let wrapper = root.join("external-wrapper/Cargo.toml");
        let wrapper_base = std::fs::read_to_string(&wrapper).unwrap();
        std::fs::write(
            &wrapper,
            format!("{wrapper_base}[dependencies]\nclap={{path=\"../clap\"}}\n"),
        )
        .unwrap();
        lock_fixture();
        let failure = validate(root).unwrap_err();
        assert!(
            failure.contains("presentation dependencies are reachable from cockpit-protocol: clap"),
            "{failure}"
        );
    }
}
