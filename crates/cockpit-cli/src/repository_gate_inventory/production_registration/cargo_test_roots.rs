use crate::gate_root_diagnostic::{GateRootDiagnostic, RootCause};
use anyhow::{Context, Result, ensure};
use cockpit_verification::{
    gate_plan::GateDefinition, incremental_impact::has_declared_gate_input,
};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Component, Path},
};
use toml::Value;

fn relative(path: &str) -> Result<&Path> {
    let result = Path::new(path);
    ensure!(
        !path.contains('\\')
            && result.components().next().is_some()
            && result
                .components()
                .all(|part| matches!(part, Component::Normal(_))),
        "non-local Cargo source registration: {path}"
    );
    Ok(result)
}

fn read_manifest(repo: &Path, path: &str) -> Result<Value> {
    const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
    let path = repo.join(relative(path)?);
    let canonical = path
        .canonicalize()
        .with_context(|| format!("resolve {}", path.display()))?;
    ensure!(
        canonical.starts_with(repo) && canonical.is_file(),
        "Cargo target inventory is outside its checkout: {}",
        path.display()
    );
    let mut contents = String::new();
    fs::File::open(&canonical)?
        .take((MAX_MANIFEST_BYTES + 1) as u64)
        .read_to_string(&mut contents)
        .with_context(|| format!("read Cargo target inventory {}", path.display()))?;
    ensure!(
        contents.len() <= MAX_MANIFEST_BYTES,
        "Cargo target inventory exceeds 1 MiB: {}",
        path.display()
    );
    toml::from_str(&contents)
        .with_context(|| format!("parse Cargo target inventory {}", path.display()))
}

fn values<'a>(args: &'a [String], flag: &'a str) -> impl Iterator<Item = &'a str> {
    args.iter().enumerate().filter_map(move |(index, arg)| {
        if arg == flag {
            args.get(index + 1).map(String::as_str)
        } else {
            arg.strip_prefix(flag)?.strip_prefix('=')
        }
    })
}

fn explicit_target(
    repo: &Path,
    manifest_path: &str,
    manifest: &Value,
    target: &str,
) -> Result<Option<String>> {
    ensure!(
        !target.is_empty()
            && target
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_')),
        "unrecognized Cargo test target: {target}"
    );
    let member = manifest_path
        .strip_suffix("/Cargo.toml")
        .or_else(|| (manifest_path == "Cargo.toml").then_some(""))
        .context("unexpected Cargo manifest path")?;
    let prefix = if member.is_empty() {
        String::new()
    } else {
        format!("{member}/")
    };
    if let Some(test) = manifest
        .get("test")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|test| test.get("name").and_then(Value::as_str) == Some(target))
        && let Some(source) = test.get("path").and_then(Value::as_str)
    {
        relative(source)?;
        let source = format!("{prefix}{source}");
        let canonical = repo
            .join(&source)
            .canonicalize()
            .with_context(|| format!("cannot locate explicit Cargo test source {source}"))?;
        ensure!(
            canonical.starts_with(repo) && canonical.is_file(),
            "invalid explicit Cargo test source {source}"
        );
        return Ok(Some(source));
    }
    if manifest
        .get("package")
        .and_then(|package| package.get("autotests"))
        .and_then(Value::as_bool)
        == Some(false)
    {
        return Ok(None);
    }
    for source in [
        format!("{prefix}tests/{target}.rs"),
        format!("{prefix}tests/{target}/main.rs"),
    ] {
        if let Ok(canonical) = repo.join(&source).canonicalize() {
            ensure!(
                canonical.starts_with(repo) && canonical.is_file(),
                "invalid Cargo test source {source}"
            );
            return Ok(Some(source));
        }
    }
    Ok(None)
}

pub(super) fn check(repo: &Path, gates: &[GateDefinition]) -> Result<()> {
    let repo = &repo
        .canonicalize()
        .context("resolve Cargo registration checkout")?;
    let workspace = read_manifest(repo, "Cargo.toml")?;
    let mut packages = BTreeMap::new();
    let mut catalog = BTreeMap::new();
    let members = workspace
        .get("workspace")
        .and_then(|workspace| workspace.get("members"))
        .and_then(Value::as_array)
        .context("Cargo workspace members are unavailable")?;
    for member in members {
        let member = member
            .as_str()
            .context("Cargo workspace member must be a path")?;
        let path = format!("{member}/Cargo.toml");
        let manifest = read_manifest(repo, &path)?;
        let name = manifest
            .get("package")
            .and_then(|package| package.get("name"))
            .and_then(Value::as_str)
            .context("Cargo workspace member is missing its package name")?;
        ensure!(
            packages.insert(name.to_owned(), path.clone()).is_none(),
            "duplicate Cargo package name {name}"
        );
        catalog.insert(path, manifest);
    }
    for gate in gates {
        if !gate
            .command
            .iter()
            .take(2)
            .map(String::as_str)
            .eq(["cargo", "test"])
        {
            continue;
        }
        let args = gate
            .command
            .split(|value| value == "--")
            .next()
            .expect("Cargo arguments");
        let mut manifests: Vec<&str> = values(args, "-p")
            .chain(values(args, "--package"))
            .map(|package| {
                packages
                    .get(package)
                    .map(String::as_str)
                    .with_context(|| format!("{}: unknown Cargo package {package}", gate.id))
            })
            .collect::<Result<_>>()?;
        if manifests.is_empty() {
            manifests.extend(values(args, "--manifest-path"));
        }
        for target in values(args, "--test") {
            let mut registered = false;
            for manifest in &manifests {
                if !catalog.contains_key(*manifest) {
                    catalog.insert((*manifest).to_owned(), read_manifest(repo, manifest)?);
                }
                let Some(source) = explicit_target(repo, manifest, &catalog[*manifest], target)?
                else {
                    continue;
                };
                registered = true;
                if !has_declared_gate_input(gate, &source) {
                    return Err(GateRootDiagnostic {
                        code: "gate_test_source_impact_unregistered",
                        checkpoint: "before_accepting_production_gate_registration",
                        gate_id: gate.id.clone(),
                        blocking_fact: format!("Cargo --test {target} directly loads {source}, but this gate's impactInputs do not match it"),
                        root_cause: RootCause::Located {
                            owner: "production gate impact registration",
                            cause: "the executable Cargo test target root was omitted from the reviewed impact map".into(),
                        },
                        authority_source: format!("{manifest} Cargo target and checkout source {source}; production map: tests/ci/repository_gate_manifest.json"),
                        next_action: format!("Register that direct source in impactInputs: add {source} to {} at tests/ci/repository_gate_manifest.json. Keep the test target, assertion, and ordinary selection policy unchanged; do not add a catch-all.", gate.id),
                        evidence_command: None,
                        verification_command: registration_recheck(),
                    }.into());
                }
            }
            if !registered {
                return Err(GateRootDiagnostic {
                    code: "gate_cargo_target_source_unconfirmed",
                    checkpoint: "before_accepting_production_gate_registration",
                    gate_id: gate.id.clone(),
                    blocking_fact: format!("Cargo --test {target} has no known source in the selected Cargo manifests"),
                    root_cause: RootCause::NotLocated,
                    authority_source: format!("registered command in tests/ci/repository_gate_manifest.json and selected Cargo manifests {manifests:?}"),
                    next_action: "Inspect the selected package and Cargo test target before editing the manifest. Repair the actual missing or mismatched source; do not substitute a different test or register a dummy source to pass the check.".into(),
                    evidence_command: Some(["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"].into_iter().map(str::to_owned).collect()),
                    verification_command: registration_recheck(),
                }.into());
            }
        }
    }
    Ok(())
}

fn registration_recheck() -> Vec<String> {
    [
        "ai-cockpit",
        "__repository-gate-inventory",
        "source-assertions",
        "--manifest",
        "tests/ci/repository_gate_manifest.json",
        "--production-registration-repo",
        ".",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}
