use anyhow::{Context, Result, ensure};
use cap_fs_ext::DirExt;
use cap_std::fs::Dir;
use serde_json::Value;
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

pub(super) const RELEASE_TARGET: &str = "x86_64-unknown-linux-gnu";
const MAX_REGISTRY: u64 = 4 * 1024 * 1024;

fn manifests(registry: &Value) -> Result<BTreeSet<PathBuf>> {
    let gates = registry["gates"]
        .as_array()
        .filter(|entries| !entries.is_empty())
        .context("exact Release Gate registry is empty or invalid")?;
    let mut paths = BTreeSet::from([PathBuf::from("Cargo.toml")]);
    for gate in gates {
        let command = gate["command"]
            .as_array()
            .context("invalid registered Release command")?;
        if command.first().and_then(Value::as_str) != Some("cargo") {
            continue;
        }
        let args = command
            .iter()
            .skip(1)
            .map(|arg| arg.as_str().context("non-string registered Cargo option"))
            .collect::<Result<Vec<_>>>()?;
        let args = args.split(|&arg| arg == "--").next().unwrap_or_default();
        if !args.contains(&"--offline") {
            continue;
        }
        let mut path = None;
        let mut args = args.iter().copied();
        while let Some(arg) = args.next() {
            ensure!(
                !arg.starts_with("--manifest-path="),
                "unsupported registered Cargo manifest option"
            );
            if arg == "--manifest-path" {
                ensure!(path.is_none(), "duplicate registered Cargo manifest option");
                path = Some(
                    args.next()
                        .context("registered Cargo manifest value is missing")?,
                );
            }
        }
        if let Some(raw) = path {
            let relative = Path::new(raw);
            ensure!(
                relative
                    .file_name()
                    .is_some_and(|value| value == "Cargo.toml")
                    && relative
                        .components()
                        .all(|part| matches!(part, Component::Normal(_)))
                    && raw.split('/').all(|part| {
                        !part.is_empty()
                            && part != "."
                            && part != ".."
                            && part.bytes().all(|byte| {
                                byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
                            })
                    })
                    && (relative == Path::new("Cargo.toml") || relative.starts_with("tests/ci")),
                "registered Cargo manifest is outside the canonical Release source layout"
            );
            paths.insert(relative.to_owned());
            ensure!(
                paths.len() <= 64,
                "registered Release Cargo inputs exceeded their bound"
            );
        }
    }
    Ok(paths)
}

pub(super) fn fetch(source: &Dir, source_path: &Path, target: &str) -> Result<()> {
    ensure!(
        [RELEASE_TARGET, "aarch64-unknown-linux-gnu"].contains(&target),
        "unsupported native Linux Cargo input target"
    );
    let ci = source.open_dir_nofollow("tests")?.open_dir_nofollow("ci")?;
    let registry = super::regular(&ci, "repository_gate_manifest.json")?;
    let mut bytes = Vec::new();
    registry.take(MAX_REGISTRY + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_REGISTRY,
        "Release Gate registry exceeded its bound"
    );
    let paths = manifests(&serde_json::from_slice(&bytes)?)?;
    for manifest in &paths {
        let mut workspace = source.try_clone()?;
        for component in manifest
            .parent()
            .context("registered manifest lacks a parent")?
            .components()
        {
            let Component::Normal(name) = component else {
                anyhow::bail!("registered Cargo manifest is not confined");
            };
            workspace = workspace.open_dir_nofollow(name)?;
        }
        super::regular(&workspace, "Cargo.toml")?;
        super::regular(&workspace, "Cargo.lock")?;
        let status = Command::new("cargo")
            .current_dir(source_path)
            .args(["fetch", "--locked", "--target", target, "--manifest-path"])
            .arg(manifest)
            .status()
            .context("prepare locked Release Cargo workspace inputs")?;
        ensure!(
            status.success(),
            "locked Release Cargo dependency preparation failed"
        );
    }
    println!(
        "Prepared {} locked Release Cargo workspace inputs",
        paths.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fetches_every_registered_offline_cargo_manifest_once() {
        let registry: serde_json::Value =
            serde_json::from_str(include_str!("../../repository_gate_manifest.json")).unwrap();
        let observed = manifests(&registry).unwrap();
        let declared = BTreeSet::from([
            PathBuf::from("Cargo.toml"),
            PathBuf::from("tests/ci/gate-plan-artifact/Cargo.toml"),
            PathBuf::from("tests/ci/repository-prechecks/Cargo.toml"),
        ]);
        assert!(observed.is_superset(&declared));
    }

    #[test]
    fn considers_only_cargo_options_and_rejects_ambiguous_or_escaping_inputs() {
        let one = |argv: &[&str]| json!({"gates":[{"command": argv}]});
        assert_eq!(
            manifests(&one(&[
                "cargo",
                "test",
                "--offline",
                "--",
                "--manifest-path",
                "outside/Cargo.toml"
            ]))
            .unwrap(),
            BTreeSet::from([PathBuf::from("Cargo.toml")])
        );
        for argv in [
            vec![
                "cargo",
                "test",
                "--offline",
                "--manifest-path",
                "../Cargo.toml",
            ],
            vec![
                "cargo",
                "test",
                "--offline",
                "--manifest-path=missing/Cargo.toml",
            ],
            vec![
                "cargo",
                "test",
                "--offline",
                "--manifest-path",
                "Cargo.toml",
                "--manifest-path",
                "tests/ci/component/Cargo.toml",
            ],
        ] {
            assert!(manifests(&one(&argv)).is_err());
        }
        for raw in [
            "tests//ci/Cargo.toml",
            "tests/./ci/Cargo.toml",
            "tests/ci/../ci/Cargo.toml",
            "tests\\ci\\Cargo.toml",
            "tests/ci/Cargo.toml/",
            "C:/tests/ci/Cargo.toml",
        ] {
            assert!(
                manifests(&one(&[
                    "cargo",
                    "test",
                    "--offline",
                    "--manifest-path",
                    raw
                ]))
                .is_err(),
                "{raw}"
            );
        }
        assert!(manifests(&json!({"gates": []})).is_err());
    }
}
