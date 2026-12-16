use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn validated_platform_ssh_fixture(root: &Path, prefix: &str) -> Option<PathBuf> {
    validate_under(root, &std::env::temp_dir(), prefix)
}

fn validate_under(root: &Path, parent: &Path, prefix: &str) -> Option<PathBuf> {
    let source = fs::symlink_metadata(root).ok()?;
    if !source.is_dir() || source.file_type().is_symlink() {
        return None;
    }
    let canonical = root.canonicalize().ok()?;
    let temp = parent.canonicalize().ok()?;
    if canonical.parent()? != temp {
        return None;
    }
    let suffix = canonical.file_name()?.to_str()?.strip_prefix(prefix)?;
    (!suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric()))
        .then_some(canonical)
}

#[test]
fn isolated_ssh_fixture_root_is_relative_to_platform_temp_and_rejects_other_paths() {
    let controlled_temp = tempfile::tempdir().unwrap();
    let unrelated = tempfile::tempdir().unwrap();
    let parent = controlled_temp.path();
    let prefix = "cockpit-v5-ssh-test.";
    let root = parent.join(format!("{prefix}testA01"));
    let other = unrelated.path().join(format!("{prefix}testB01"));
    let wrong_name = parent.join("ordinary-directory");
    for candidate in [&root, &other, &wrong_name] {
        fs::create_dir(candidate).unwrap();
    }
    assert_eq!(
        validate_under(&root, parent, prefix),
        Some(root.canonicalize().unwrap())
    );
    assert!(validate_under(&other, parent, prefix).is_none());
    assert!(validate_under(&wrong_name, parent, prefix).is_none());
    let nested = root.join(format!("{prefix}testC01"));
    fs::create_dir(&nested).unwrap();
    assert!(validate_under(&nested, parent, prefix).is_none());
    #[cfg(unix)]
    {
        let alias = parent.join(format!("{prefix}testD01"));
        std::os::unix::fs::symlink(&root, &alias).unwrap();
        assert!(validate_under(&alias, parent, prefix).is_none());
    }
}
