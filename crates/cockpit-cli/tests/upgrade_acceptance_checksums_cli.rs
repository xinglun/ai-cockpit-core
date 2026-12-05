use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use tempfile::tempdir;

fn generate_sums(directory: &Path, exclude_nested_sums: bool) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-release"));
    command
        .args(["staged-acceptance-checksums", "--directory"])
        .arg(directory)
        .arg("--write");
    if exclude_nested_sums {
        command.arg("--exclude-nested-sha256sums");
    }
    command.output().unwrap()
}

#[test]
fn upgrade_generation_keeps_sorted_relative_paths_and_excludes_nested_sums_files() {
    let fixture = tempdir().unwrap();
    let root = fixture.path();
    fs::create_dir(root.join("nested")).unwrap();
    fs::write(root.join("a.txt"), b"first\n").unwrap();
    fs::write(root.join("nested/with space.txt"), b"nested\n").unwrap();
    fs::write(root.join("nested/SHA256SUMS"), b"stale\n").unwrap();
    fs::write(root.join("z.txt"), b"last\n").unwrap();
    fs::write(root.join("SHA256SUMS"), b"previous\n").unwrap();

    let output = generate_sums(root, true);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        fs::read_to_string(root.join("SHA256SUMS")).unwrap(),
        concat!(
            "b640e840b19d378660b32fb51ae18d67dccb4a8596a29e7bd72c1b2ae5928f41  a.txt\n",
            "370a8c04b8a65bb4494275eec227f1b694db04c76da6b0b8ae88ed1ab19790a3  nested/with space.txt\n",
            "761d1fb145ca8c7130231412276df60f34dd34554c4d174b973a45e3222475a9  z.txt\n",
        )
    );
}

#[test]
fn ordinary_staged_generation_still_includes_nested_sums_files() {
    let fixture = tempdir().unwrap();
    let root = fixture.path();
    fs::create_dir(root.join("nested")).unwrap();
    fs::write(root.join("nested/SHA256SUMS"), b"stale\n").unwrap();
    fs::write(root.join("result.json"), b"{}\n").unwrap();

    let output = generate_sums(root, false);
    assert!(output.status.success(), "{output:?}");
    let sums = fs::read_to_string(root.join("SHA256SUMS")).unwrap();
    assert!(
        sums.lines()
            .any(|line| line.ends_with("  nested/SHA256SUMS")),
        "nested sums remain included for the existing staged-acceptance caller: {sums}"
    );
}

#[test]
fn checksum_generation_reports_missing_directory() {
    let fixture = tempdir().unwrap();
    let output = generate_sums(&fixture.path().join("missing"), true);
    assert!(!output.status.success(), "{output:?}");
}

#[cfg(unix)]
#[test]
fn checksum_generation_reports_unwritable_directory_without_replacing_existing_sums() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = tempdir().unwrap();
    let root = fixture.path();
    fs::write(root.join("result.json"), b"{}\n").unwrap();
    fs::write(root.join("SHA256SUMS"), b"previous\n").unwrap();
    fs::set_permissions(root, fs::Permissions::from_mode(0o555)).unwrap();

    let output = generate_sums(root, true);

    fs::set_permissions(root, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(fs::read(root.join("SHA256SUMS")).unwrap(), b"previous\n");
}

#[cfg(unix)]
#[test]
fn upgrade_generation_does_not_skip_a_nested_sums_symlink() {
    use std::os::unix::fs::symlink;

    let fixture = tempdir().unwrap();
    let root = fixture.path();
    fs::create_dir(root.join("nested")).unwrap();
    fs::write(root.join("nested/target"), b"target\n").unwrap();
    symlink(root.join("nested/target"), root.join("nested/SHA256SUMS")).unwrap();

    let output = generate_sums(root, true);
    assert!(!output.status.success(), "{output:?}");
}
