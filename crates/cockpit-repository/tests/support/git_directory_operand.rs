use std::path::Path;

pub(crate) fn git_directory_operand(path: &Path) -> String {
    let canonical = path.canonicalize().expect("fixture directory identity");
    assert!(canonical.is_dir());
    #[cfg(windows)]
    let operand = cockpit_git::canonical_windows_git_operand(&canonical)
        .expect("verified local Git directory operand")
        .into_owned();
    #[cfg(not(windows))]
    let operand = canonical
        .to_str()
        .expect("UTF-8 fixture directory")
        .to_owned();
    assert_eq!(Path::new(&operand).canonicalize().unwrap(), canonical);
    operand
}
