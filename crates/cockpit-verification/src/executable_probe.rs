use std::{fs, path::Path};

pub fn is_executable_regular_file_following_links(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    let is_executable = {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    };
    #[cfg(not(unix))]
    let is_executable = true;
    metadata.is_file() && is_executable
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executable_probe_preserves_following_link_and_platform_mode_semantics() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("executable");
        std::fs::write(&path, b"fixture").unwrap();
        assert!(!is_executable_regular_file_following_links(temp.path()));
        assert!(!is_executable_regular_file_following_links(
            &temp.path().join("missing")
        ));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            assert!(!is_executable_regular_file_following_links(&path));
            std::fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            let link = temp.path().join("link");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            assert!(is_executable_regular_file_following_links(&link));
        }
        assert!(is_executable_regular_file_following_links(&path));
    }
}
