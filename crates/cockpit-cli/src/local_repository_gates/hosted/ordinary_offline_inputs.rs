#![allow(dead_code)]

use super::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
};

const CRATES_INDEX: &str = "index.crates.io-1949cf8c6b5b557f";
const CRATES_ORIGIN: &str = "registry+https://github.com/rust-lang/crates.io-index";
const HOST_TARGET: &str = "x86_64-unknown-linux-gnu";
const MAX_ARCHIVE: u64 = 32 * 1024 * 1024;
const MAX_TOTAL_ARCHIVES: u64 = 64 * 1024 * 1024;
const MAX_INDEX: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Package {
    name: String,
    version: String,
}

impl Package {
    fn checked(name: &str, version: &str) -> Result<Self> {
        ensure!(
            !name.is_empty()
                && name.len() <= 128
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                && !version.is_empty()
                && version.len() <= 128
                && version.as_bytes()[0].is_ascii_digit()
                && version
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b)),
            "unsupported locked package identity"
        );
        Ok(Self {
            name: name.into(),
            version: version.into(),
        })
    }

    fn archive(&self) -> String {
        format!("{}-{}.crate", self.name, self.version)
    }

    fn sparse_index(&self) -> PathBuf {
        let name = self.name.to_ascii_lowercase();
        match name.len() {
            1 | 2 => PathBuf::from(name.len().to_string()).join(name),
            3 => PathBuf::from("3").join(&name[..1]).join(name.as_str()),
            _ => PathBuf::from(&name[..2])
                .join(&name[2..4])
                .join(name.as_str()),
        }
    }
}

fn bounded_public_input(root: &Path, relative: &Path, limit: u64) -> Result<Vec<u8>> {
    let file = resolve_repo_file(root, relative, "public offline registry input")?;
    ensure!(
        file == root.join(relative),
        "public offline registry path is redirected"
    );
    let mut input = Vec::new();
    fs::File::open(&file)?
        .take(limit + 1)
        .read_to_end(&mut input)?;
    ensure!(
        !input.is_empty() && input.len() as u64 <= limit,
        "registry input exceeds its private bound"
    );
    Ok(input)
}

fn locked_packages(source: &Path, locks: &[PathBuf]) -> Result<BTreeMap<Package, String>> {
    let mut expected = BTreeMap::new();
    for lock in locks {
        let raw = bounded_public_input(source, lock, 4 * 1024 * 1024)?;
        let parsed: toml::Value = toml::from_str(std::str::from_utf8(&raw)?)
            .with_context(|| format!("parse checked Cargo lockfile {}", lock.display()))?;
        let packages = parsed
            .get("package")
            .and_then(toml::Value::as_array)
            .context("invalid Cargo lock inventory")?;
        for fields in packages {
            let value = |key| fields.get(key).and_then(toml::Value::as_str);
            let Some(origin) = value("source") else {
                continue;
            };
            ensure!(
                origin == CRATES_ORIGIN,
                "offline custody supports only locked public crates.io packages"
            );
            let package = Package::checked(
                value("name").context("missing name")?,
                value("version").context("missing version")?,
            )?;
            let digest = value("checksum")
                .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                .context("missing exact archive lock checksum")?
                .to_owned();
            ensure!(
                expected
                    .insert(package, digest.clone())
                    .is_none_or(|old| old == digest),
                "tracked lockfiles disagree about an archive digest"
            );
        }
    }
    Ok(expected)
}

fn cargo_probe(command: &mut Command, deadline: Instant, label: &str) -> Result<Output> {
    let (output, stop) =
        session::capture_until(command, Some(Duration::from_secs(60)), Some(deadline))?;
    require_completed_capture(stop, label)?;
    ensure!(
        output.status.success(),
        "{label} failed; private ordinary workspace cannot start"
    );
    Ok(output)
}

pub(super) fn stage(
    source: &Path,
    private_cargo: &Path,
    original_home: &Path,
    locks: &[PathBuf],
    deadline: Instant,
) -> Result<()> {
    let expected = locked_packages(source, locks)?;
    ensure!(
        !expected.is_empty() && !locks.is_empty() && locks.len() <= 32,
        "missing locked public input inventory"
    );
    let mut selected = BTreeSet::new();
    for lock in locks {
        let manifest = lock.with_file_name("Cargo.toml");
        let output = cargo_probe(
            Command::new("cargo")
                .current_dir(source)
                .env("CARGO_HOME", original_home)
                .env("CARGO_REGISTRIES_CRATES_IO_PROTOCOL", "sparse")
                .args([
                    "metadata",
                    "--locked",
                    "--offline",
                    "--filter-platform",
                    HOST_TARGET,
                    "--format-version",
                    "1",
                    "--manifest-path",
                ])
                .arg(manifest)
                .stdin(Stdio::null()),
            deadline,
            "resolve locked Linux-only inputs",
        )?;
        let metadata: Value = serde_json::from_slice(&output.stdout)?;
        let packages = metadata["packages"]
            .as_array()
            .context("invalid filtered Cargo inventory")?;
        for item in packages.iter().filter(|value| !value["source"].is_null()) {
            ensure!(
                item["source"] == CRATES_ORIGIN,
                "unexpected Cargo metadata registry"
            );
            let id = Package::checked(
                item["name"].as_str().context("missing selected package")?,
                item["version"]
                    .as_str()
                    .context("missing selected version")?,
            )?;
            ensure!(
                expected.contains_key(&id),
                "Cargo selected an archive outside tracked locks"
            );
            selected.insert(id);
        }
    }
    ensure!(
        !selected.is_empty() && private_cargo.read_dir()?.next().is_none(),
        "private cargo root is populated or resolution is empty"
    );
    let origin = original_home.join("registry").canonicalize()?;
    let destination = private_cargo.join("registry");
    let cache = Path::new("cache").join(CRATES_INDEX);
    let index = Path::new("index").join(CRATES_INDEX);
    fs::create_dir_all(destination.join(&cache))?;
    fs::create_dir_all(destination.join(&index))?;
    fs::write(
        destination.join(&index).join("config.json"),
        br#"{"dl":"https://static.crates.io/crates","api":"https://crates.io"}"#,
    )?;
    let indices: BTreeSet<_> = expected.keys().map(Package::sparse_index).collect();
    for relative in indices {
        ensure!(
            Instant::now() < deadline,
            "private Cargo index staging exceeded the original cutoff"
        );
        let relative = index.join(".cache").join(relative);
        let record = bounded_public_input(&origin, &relative, MAX_INDEX)?;
        let destination = destination.join(relative);
        fs::create_dir_all(destination.parent().context("sparse index parent")?)?;
        fs::write(destination, record)?;
    }
    let mut sum = 0_u64;
    for package in selected {
        ensure!(
            Instant::now() < deadline,
            "private Cargo archive staging exceeded the original cutoff"
        );
        let relative = cache.join(package.archive());
        let archive = bounded_public_input(&origin, &relative, MAX_ARCHIVE)?;
        sum += archive.len() as u64;
        ensure!(
            sum <= MAX_TOTAL_ARCHIVES
                && hex::encode(Sha256::digest(&archive)) == expected[&package],
            "public archive bytes exceed budget or differ from tracked Cargo.lock"
        );
        fs::write(destination.join(relative), archive)?;
    }
    for lock in locks {
        cargo_probe(
            Command::new("cargo")
                .current_dir(source)
                .env("CARGO_HOME", private_cargo)
                .env("CARGO_REGISTRIES_CRATES_IO_PROTOCOL", "sparse")
                .args([
                    "fetch",
                    "--locked",
                    "--offline",
                    "--target",
                    HOST_TARGET,
                    "--manifest-path",
                ])
                .arg(lock.with_file_name("Cargo.toml"))
                .stdin(Stdio::null()),
            deadline,
            "prove staged offline Linux inputs",
        )?;
    }
    ensure!(
        Instant::now() < deadline,
        "private Cargo inputs were not ready by original cutoff"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracked_generated_cargo_lockfiles_are_parsed_as_documents() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().canonicalize().unwrap();
        let locks = [
            "Cargo.lock",
            "tests/ci/development-check/Cargo.lock",
            "tests/ci/gate-plan-artifact/Cargo.lock",
            "tests/ci/repository-prechecks/Cargo.lock",
        ]
        .map(PathBuf::from);
        let bytes: [&[u8]; 4] = [
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock")),
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/ci/development-check/Cargo.lock"
            )),
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/ci/gate-plan-artifact/Cargo.lock"
            )),
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/ci/repository-prechecks/Cargo.lock"
            )),
        ];
        for (path, contents) in locks.iter().zip(bytes) {
            let path = source.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, contents).unwrap();
        }
        let expected = locked_packages(&source, &locks).unwrap();
        assert!(!locked_packages(&source, &locks[..1]).unwrap().is_empty());
        assert!(!locked_packages(&source, &locks[2..3]).unwrap().is_empty());
        for lock in &locks {
            let single = locked_packages(&source, std::slice::from_ref(lock)).unwrap();
            assert!(
                single
                    .iter()
                    .all(|(package, digest)| expected.get(package) == Some(digest))
            );
        }
        let invalid = tempfile::tempdir().unwrap();
        let invalid = invalid.path().canonicalize().unwrap();
        fs::write(invalid.join("Cargo.lock"), b"[bad incomplete key").unwrap();
        let error = locked_packages(&invalid, &locks[..1]).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("parse checked Cargo lockfile Cargo.lock")
        );
    }
}
