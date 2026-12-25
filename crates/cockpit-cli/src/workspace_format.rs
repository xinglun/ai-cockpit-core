use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs,
    path::{Component, Path, PathBuf},
    process::Command,
};

pub(crate) const COMMAND: &str = "__workspace-format";

fn cargo() -> Command {
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

pub(super) fn run(mut args: impl Iterator<Item = OsString>) -> i32 {
    if args.next().is_some() {
        eprintln!("workspace format does not accept arguments");
        return 1;
    }
    match std::env::current_dir()
        .context("locating the checkout")
        .and_then(|root| check(&root))
    {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("workspace format: {error:#}");
            1
        }
    }
}

fn check(root: &Path) -> Result<()> {
    check_with(root, Command::status)
}

fn check_with(
    root: &Path,
    execute: impl Fn(&mut Command) -> std::io::Result<std::process::ExitStatus>,
) -> Result<()> {
    let mut failed = Vec::new();
    let (workspaces, tracked) = workspace_manifests(root)?;
    for manifest in workspaces {
        for package in workspace_packages(root, &manifest, &tracked)? {
            println!(
                "Checking Rust formatting: {} package {package}",
                manifest.display()
            );
            let started = std::time::Instant::now();
            let mut command = cargo();
            command
                .current_dir(root)
                .args(["fmt", "--manifest-path"])
                .arg(&manifest)
                .args(["--package", &package, "--", "--check"]);
            let status = execute(&mut command).with_context(|| {
                format!(
                    "starting cargo fmt for {} package {package}",
                    manifest.display()
                )
            })?;
            println!(
                "Rust formatting OUT: {} package {package} status={status} elapsedMs={}",
                manifest.display(),
                started.elapsed().as_millis()
            );
            if !status.success() {
                failed.push(format!("{} ({package}: {status})", manifest.display()));
            }
        }
    }
    ensure!(failed.is_empty(), "rustfmt failed: {}", failed.join(", "));
    Ok(())
}

fn workspace_packages(
    root: &Path,
    manifest: &Path,
    tracked: &BTreeSet<PathBuf>,
) -> Result<BTreeSet<String>> {
    let output = cargo()
        .current_dir(root)
        .args([
            "metadata",
            "--no-deps",
            "--format-version",
            "1",
            "--manifest-path",
        ])
        .arg(manifest)
        .output()
        .with_context(|| format!("listing workspace packages for {}", manifest.display()))?;
    ensure!(
        output.status.success(),
        "cargo metadata failed for {}: {}",
        manifest.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let members = metadata["workspace_members"]
        .as_array()
        .context("missing workspace members")?;
    let packages = metadata["packages"]
        .as_array()
        .context("missing workspace packages")?;
    let mut names = BTreeSet::new();
    for member in members {
        let package = packages
            .iter()
            .find(|package| package.get("id") == Some(member))
            .context("workspace member missing from Cargo package inventory")?;
        let package_manifest = package["manifest_path"]
            .as_str()
            .context("workspace package manifest is missing")?;
        ensure!(
            tracked.contains(&Path::new(package_manifest).canonicalize()?),
            "workspace package manifest is not tracked: {package_manifest}"
        );
        for dependency in package["dependencies"]
            .as_array()
            .context("missing package dependencies")?
        {
            if let Some(path) = dependency.get("path").and_then(serde_json::Value::as_str) {
                let dependency_manifest = Path::new(path).join("Cargo.toml").canonicalize()?;
                ensure!(
                    tracked.contains(&dependency_manifest),
                    "local dependency manifest is not tracked: {}",
                    dependency_manifest.display()
                );
            }
        }
        let name = package["name"]
            .as_str()
            .context("workspace package name is missing")?;
        ensure!(
            names.insert(name.to_owned()),
            "duplicate workspace package name: {name}"
        );
    }
    ensure!(
        !names.is_empty(),
        "workspace package inventory is empty: {}",
        manifest.display()
    );
    Ok(names)
}

fn workspace_manifests(root: &Path) -> Result<(BTreeSet<PathBuf>, BTreeSet<PathBuf>)> {
    let output = Command::new("git")
        .current_dir(root)
        .args([
            "ls-files",
            "--full-name",
            "-z",
            "--",
            "Cargo.toml",
            ":(glob)**/Cargo.toml",
        ])
        .output()
        .context("listing tracked Cargo manifests")?;
    ensure!(
        output.status.success(),
        "git ls-files failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let names = std::str::from_utf8(&output.stdout)?
        .strip_suffix('\0')
        .context("no tracked Cargo manifests")?;
    let checkout = root.canonicalize()?;
    let mut manifests = BTreeMap::new();
    for name in names.split('\0') {
        let path = Path::new(name);
        ensure!(
            path.components()
                .all(|part| matches!(part, Component::Normal(_)))
                && path.file_name().is_some_and(|name| name == "Cargo.toml"),
            "invalid tracked Cargo manifest: {name:?}"
        );
        let path: PathBuf = path.components().collect();
        let file = root.join(&path);
        ensure!(
            fs::symlink_metadata(&file)?.is_file(),
            "not a regular Cargo manifest: {name}"
        );
        let file = file.canonicalize()?;
        ensure!(
            file.starts_with(&checkout),
            "Cargo manifest outside checkout: {name}"
        );
        ensure!(
            manifests.insert(file, path).is_none(),
            "duplicate tracked Cargo manifest: {name}"
        );
    }
    ensure!(
        manifests
            .values()
            .any(|path| path == Path::new("Cargo.toml")),
        "start workspace format at the repository root"
    );
    let roots = manifests
        .values()
        .map(|manifest| {
            let output = cargo()
                .current_dir(root)
                .args([
                    "locate-project",
                    "--workspace",
                    "--message-format",
                    "json",
                    "--manifest-path",
                ])
                .arg(manifest)
                .output()
                .with_context(|| format!("locating workspace for {}", manifest.display()))?;
            ensure!(
                output.status.success(),
                "cargo locate-project failed for {}: {}",
                manifest.display(),
                String::from_utf8_lossy(&output.stderr)
            );
            let answer: serde_json::Value = serde_json::from_slice(&output.stdout)?;
            let reported = answer
                .get("root")
                .and_then(serde_json::Value::as_str)
                .context("Cargo did not report a workspace root")?;
            let selected = Path::new(reported).canonicalize()?;
            manifests.get(&selected).cloned().with_context(|| {
                format!(
                    "Cargo resolved {} outside the tracked manifests",
                    manifest.display()
                )
            })
        })
        .collect::<Result<BTreeSet<_>>>()?;
    Ok((roots, manifests.into_keys().collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::Path};

    fn write_package(root: &Path, name: &str, workspace: bool, source: &str) {
        fs::create_dir_all(root.join("src")).unwrap();
        let manifest = format!(
            "[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n{}",
            if workspace { "[workspace]\n" } else { "" }
        );
        fs::write(root.join("Cargo.toml"), manifest).unwrap();
        fs::write(root.join("src/lib.rs"), source).unwrap();
    }

    fn git(root: &Path, args: &[&str]) {
        let output = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}: {:?}", args, output.stderr);
    }

    fn check_fixture(root: &Path) -> Result<()> {
        check_with(root, |command| {
            let output = command.output()?;
            print!("{}", String::from_utf8_lossy(&output.stdout));
            eprint!("{}", String::from_utf8_lossy(&output.stderr));
            Ok(output.status)
        })
    }

    #[test]
    fn root_only_format_misses_nested_standalone_workspaces() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nresolver = \"2\"\nmembers = [\"member\", \"non-default\"]\ndefault-members = [\"member\"]\n",
        )
        .unwrap();
        let formatted = "pub fn reference() {}\n";
        let unformatted = "pub fn reference(){  }\n";
        write_package(&root.join("member"), "member", false, formatted);
        write_package(&root.join("non-default"), "non-default", false, formatted);
        let parent = root.join("tools/parent");
        write_package(&parent, "parent-tool", true, formatted);
        let mut parent_manifest = fs::read_to_string(parent.join("Cargo.toml")).unwrap();
        parent_manifest.push_str("exclude = [\"nested\"]\n");
        fs::write(parent.join("Cargo.toml"), parent_manifest).unwrap();
        let nested = parent.join("nested");
        write_package(&nested, "nested-tool", true, unformatted);
        git(root, &["init", "-q"]);
        git(root, &["add", "-A"]);
        write_package(&root.join("untracked"), "untracked-tool", true, unformatted);
        let (workspaces, tracked) = workspace_manifests(root).unwrap();
        assert_eq!(
            workspaces,
            [
                PathBuf::from("Cargo.toml"),
                ["tools", "parent", "Cargo.toml"].iter().collect(),
                ["tools", "parent", "nested", "Cargo.toml"].iter().collect(),
            ]
            .into_iter()
            .collect()
        );
        assert_eq!(
            workspace_packages(root, Path::new("Cargo.toml"), &tracked).unwrap(),
            ["member".to_owned(), "non-default".to_owned()]
                .into_iter()
                .collect()
        );
        assert_eq!(
            workspace_packages(root, &PathBuf::from("tools/parent/Cargo.toml"), &tracked).unwrap(),
            ["parent-tool".to_owned()].into_iter().collect()
        );
        assert_eq!(run(["unexpected".into()].into_iter()), 1);

        let old = cargo()
            .current_dir(root)
            .args(["fmt", "--all", "--", "--check"])
            .status()
            .unwrap();
        assert!(old.success(), "fixture root format must pass on its own");
        assert!(
            check_fixture(root).is_err(),
            "candidate Gate must reject bad format in the nested standalone package"
        );
        assert_eq!(
            fs::read_to_string(nested.join("src/lib.rs")).unwrap(),
            unformatted
        );
        fs::write(nested.join("src/lib.rs"), formatted).unwrap();
        assert!(
            check_fixture(root).is_ok(),
            "all covered workspaces now pass"
        );
        let non_default = root.join("non-default/src/lib.rs");
        fs::write(&non_default, unformatted).unwrap();
        assert!(
            check_fixture(root).is_err(),
            "non-default workspace members must still be checked"
        );
        assert_eq!(fs::read_to_string(&non_default).unwrap(), unformatted);
        fs::write(&non_default, formatted).unwrap();
        assert!(check_fixture(root).is_ok());
    }
}
