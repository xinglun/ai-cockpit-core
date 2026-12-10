use super::read_regular_file_beneath_with_interleave;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

struct TemporaryDirectories(Vec<PathBuf>);

impl Drop for TemporaryDirectories {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = fs::remove_dir_all(path);
        }
    }
}

#[test]
fn moving_an_open_read_set_parent_outside_during_read_is_not_trusted() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock")
        .as_nanos();
    let base = std::env::temp_dir().join(format!(
        "cockpit-read-set-move-{}-{nonce}",
        std::process::id()
    ));
    let root = base.join("repository");
    let outside = base.join("outside");
    fs::create_dir_all(root.join("inputs")).expect("create in-repository input directory");
    fs::create_dir_all(&outside).expect("create outside directory");
    let _cleanup = TemporaryDirectories(vec![base.clone()]);
    fs::write(root.join("inputs/input.txt"), b"opened-before-move\n")
        .expect("write original input");
    let moved = outside.join("moved-inputs");
    let replacement = outside.join("replacement-inputs");
    let mut bytes_read_while_outside = Vec::new();

    let observed = read_regular_file_beneath_with_interleave(
        &root,
        Path::new("inputs/input.txt"),
        |opened_file| {
            fs::rename(root.join("inputs"), &moved)
                .expect("move opened parent outside the repository");
            fs::create_dir(root.join("inputs")).expect("replace original parent path");
            fs::write(root.join("inputs/input.txt"), b"replacement-inside\n")
                .expect("write replacement input");
            opened_file
                .read_to_end(&mut bytes_read_while_outside)
                .expect("read from the opened handle while its directory is outside");
            fs::rename(root.join("inputs"), replacement)
                .expect("move replacement away from the registered path");
            fs::rename(&moved, root.join("inputs"))
                .expect("restore the original directory after the outside read");
        },
    );

    assert_eq!(
        bytes_read_while_outside, b"opened-before-move\n",
        "the interleaving must prove that bytes were actually read while the held parent was outside"
    );
    assert_eq!(
        observed, None,
        "bytes read through a directory moved outside the repository must not enter the reuse identity"
    );
}
