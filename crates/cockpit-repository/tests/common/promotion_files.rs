use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(crate) struct PromotionFiles {
    pub(crate) regular: BTreeMap<PathBuf, Vec<u8>>,
    pub(crate) links: BTreeMap<PathBuf, PathBuf>,
}

pub(crate) fn promotion_files(root: &Path) -> PromotionFiles {
    fn collect(root: &Path, directory: &Path, files: &mut PromotionFiles) {
        for entry in fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            let path = entry.path();
            let relative = path.strip_prefix(root).unwrap().to_path_buf();
            if kind.is_dir() {
                collect(root, &path, files);
            } else if kind.is_symlink() {
                files.links.insert(relative, fs::read_link(&path).unwrap());
            } else {
                assert!(kind.is_file(), "unexpected entry: {path:?}");
                files.regular.insert(relative, fs::read(&path).unwrap());
            }
        }
    }
    let mut files = PromotionFiles::default();
    collect(root, root, &mut files);
    files
}

pub(crate) fn regular_file_bytes(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let files = promotion_files(root);
    assert!(
        files.links.is_empty(),
        "unexpected links: {:?}",
        files.links
    );
    files.regular
}
