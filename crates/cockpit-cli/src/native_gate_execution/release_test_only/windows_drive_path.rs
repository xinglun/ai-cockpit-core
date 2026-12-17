use anyhow::{Context, Result, ensure};
use std::{
    ffi::OsString,
    fs,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::MetadataExt,
    },
    path::{Component, Path, PathBuf, Prefix},
};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

fn exact_dos_drive_spelling(path: &Path) -> Result<Vec<u16>> {
    const VERBATIM: [u16; 4] = [92, 92, 63, 92];
    ensure!(
        path.is_absolute()
            && matches!(
                path.components().next(),
                Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
            ),
        "native Windows tests require an absolute DOS drive path"
    );
    let raw: Vec<_> = path.as_os_str().encode_wide().collect();
    let dos = raw.strip_prefix(&VERBATIM).unwrap_or(&raw);
    ensure!(
        dos.get(1) == Some(&58)
            && dos.get(2) == Some(&92)
            && dos[3..].split(|unit| *unit == 92).all(|part| {
                (!part.is_empty() || dos.len() == 3)
                    && part != [46]
                    && part != [46, 46]
                    && !matches!(part.last(), Some(32 | 46))
                    && !part.iter().any(|unit| matches!(*unit, 0 | 47 | 58))
            }),
        "native Windows path contains an alias or an unsafe DOS component"
    );
    let mut identity = dos.to_vec();
    identity[0] = u16::from(u8::try_from(identity[0])?.to_ascii_uppercase());
    Ok(identity)
}

pub(super) fn canonical_exact(path: &Path) -> Result<PathBuf> {
    let identity = exact_dos_drive_spelling(path)?;
    for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        ensure!(
            fs::symlink_metadata(part)
                .context("observe native Windows path component")?
                .file_attributes()
                & FILE_ATTRIBUTE_REPARSE_POINT
                == 0,
            "native Windows paths must not traverse junctions or other reparse points"
        );
    }
    let actual = path
        .canonicalize()
        .context("resolve exact native Windows drive path")?;
    ensure!(
        identity == exact_dos_drive_spelling(&actual)?,
        "native Windows path canonicalizes to a different drive or component"
    );
    Ok(actual)
}

pub(super) fn path_for_search_directory(path: &Path) -> Result<PathBuf> {
    let actual = canonical_exact(path)?;
    Ok(PathBuf::from(OsString::from_wide(
        &exact_dos_drive_spelling(&actual)?,
    )))
}

#[test]
fn drive_spelling_rejects_foreign_namespaces_traversal_and_path_aliases() {
    assert_eq!(
        exact_dos_drive_spelling(Path::new(r"d:\build dir\candidate")).unwrap(),
        exact_dos_drive_spelling(Path::new(r"\\?\D:\build dir\candidate")).unwrap()
    );
    assert_ne!(
        exact_dos_drive_spelling(Path::new(r"D:\build\candidate")).unwrap(),
        exact_dos_drive_spelling(Path::new(r"E:\build\candidate")).unwrap()
    );
    for invalid in [
        r"\\server\share\candidate",
        r"\\?\UNC\server\share\candidate",
        r"\\.\D:\candidate",
        r"D:candidate",
        r"D:\a\..\candidate",
        r"D:\a\ .\candidate",
        r"D:\candidate:alternate",
        r"D:/candidate",
    ] {
        assert!(
            exact_dos_drive_spelling(Path::new(invalid)).is_err(),
            "{invalid}"
        );
    }
}

#[test]
fn equivalent_dos_and_verbatim_paths_resolve_to_the_same_real_file() {
    let dir = tempfile::tempdir().unwrap();
    let canonical = dir.path().canonicalize().unwrap();
    let file = canonical.join("native fixture space");
    fs::write(&file, b"fixed").unwrap();
    let resolved = file.canonicalize().unwrap();
    let dos = PathBuf::from(OsString::from_wide(
        &exact_dos_drive_spelling(&resolved).unwrap(),
    ));
    assert_eq!(canonical_exact(&dos).unwrap(), resolved);
    assert_eq!(canonical_exact(&resolved).unwrap(), resolved);
}
