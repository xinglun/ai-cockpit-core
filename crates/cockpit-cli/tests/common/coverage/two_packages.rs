use std::{fs, path::Path, process::Command};

pub fn create(repository: &Path) {
    fs::write(
        repository.join("Cargo.toml"),
        "[workspace]\nresolver = \"2\"\nmembers = [\"alpha\", \"beta\"]\n",
    )
    .expect("workspace manifest");
    for package in ["alpha", "beta"] {
        let root = repository.join(package);
        fs::create_dir_all(root.join("src")).expect("package source directory");
        fs::write(
            root.join("Cargo.toml"),
            format!("[package]\nname = \"{package}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        )
        .expect("package manifest");
        fs::write(
            root.join("src/lib.rs"),
            format!(
                "pub fn marker() -> &'static str {{ \"{package}\" }}\n#[cfg(test)] mod tests {{ #[test] fn fixture_passes() {{ assert_eq!(super::marker(), \"{package}\"); }} }}\n"
            ),
        )
        .expect("package source");
    }
    let lock = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(repository)
        .output()
        .expect("generate fixture lockfile");
    assert!(
        lock.status.success(),
        "{}",
        String::from_utf8_lossy(&lock.stderr)
    );
}
