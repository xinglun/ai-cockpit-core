use super::*;
use std::io;

const WI: &str = "fixture";

fn fixture() -> (tempfile::TempDir, cap_std::fs::Dir) {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(amendment_directory(tmp.path(), WI)).unwrap();
    let root =
        cap_std::fs::Dir::open_ambient_dir(tmp.path(), cap_std::ambient_authority()).unwrap();
    (tmp, root)
}

#[test]
fn empty_directory_is_empty() {
    let (tmp, root) = fixture();
    let dir = amendment_directory(tmp.path(), WI);
    let held = journal_chain(tmp.path(), &root, WI, &dir).unwrap();
    scan_held(
        &dir,
        &held[2],
        || confirm_chain(tmp.path(), &root, WI, &dir, &held),
        |_, _, _| panic!("unexpected entry"),
    )
    .unwrap();
}

#[test]
fn original_names_and_record_bytes() {
    let (tmp, root) = fixture();
    let dir = amendment_directory(tmp.path(), WI);
    let file = "00000001.prepared.json";
    let bytes = b"{ }\n";
    fs::write(dir.join(file), bytes).unwrap();
    let held = journal_chain(tmp.path(), &root, WI, &dir).unwrap();
    let mut seen = 0;
    scan_held(
        &dir,
        &held[2],
        || confirm_chain(tmp.path(), &root, WI, &dir, &held),
        |name, path, regular| {
            assert_eq!(name, file);
            assert_eq!(path, dir.join(file));
            require_file(&path, regular)?;
            assert_eq!(
                crate::read_cap_file_nofollow_bounded(
                    &held[2],
                    name.to_str().unwrap(),
                    &path,
                    bytes.len() as u64
                )?,
                bytes
            );
            seen += 1;
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(seen, 1);
    assert_eq!(fs::read(dir.join(file)).unwrap(), bytes);
}

#[test]
fn ordinary_nonfile_keeps_state_path() {
    let (tmp, root) = fixture();
    let dir = amendment_directory(tmp.path(), WI);
    let sub = dir.join("folder");
    fs::create_dir(&sub).unwrap();
    let held = journal_chain(tmp.path(), &root, WI, &dir).unwrap();
    let result = scan_held(
        &dir,
        &held[2],
        || confirm_chain(tmp.path(), &root, WI, &dir, &held),
        |_, path, regular| require_file(&path, regular),
    );
    assert!(
        matches!(result,Err(ObserverError::State{path,message}) if path==sub && message=="amendment history contains a non-file entry")
    );
}

#[test]
fn entry_error_preserves_directory_source() {
    let dir = Path::new("journal");
    let result = scan_io::<cap_std::fs::DirEntry>(dir, Err(io::Error::other("iteration")));
    assert!(
        matches!(result,Err(ObserverError::Read{path,source}) if path==dir && source.to_string()=="iteration")
    );
}

#[test]
fn metadata_error_preserves_item_source() {
    let file = Path::new("journal/item");
    let result = scan_io::<cap_std::fs::Metadata>(file, Err(io::Error::other("metadata")));
    assert!(
        matches!(result,Err(ObserverError::Read{path,source}) if path==file && source.to_string()=="metadata")
    );
}

#[test]
fn uncertain_identity_overrides_scan() {
    for scan in [Ok(()), Err(state_error("item", "provisional"))] {
        let result = finish_scan(scan, Err(state_error("journal", "unconfirmed")));
        assert!(
            matches!(result,Err(ObserverError::State{path,message}) if path==Path::new("journal") && message=="unconfirmed")
        );
    }
}
