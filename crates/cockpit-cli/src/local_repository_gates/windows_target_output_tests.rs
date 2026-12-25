use super::{fs, resolve_repo_file, resolve_target_output, resolve_windows_hosted_output};
use std::path::Path;

#[test]
fn local_and_hosted_report_resolve_the_same_canonical_target() {
    let fixture = tempfile::tempdir().unwrap();
    let checkout = fixture.path().join("repo");
    let unrelated = fixture.path().join("other");
    fs::create_dir_all(&checkout).unwrap();
    fs::create_dir_all(&unrelated).unwrap();
    let canonical = checkout.canonicalize().unwrap();
    let suffix = Path::new(r"target\new\report.json");
    for repository in [&checkout, &canonical] {
        for input in [
            checkout.join(suffix),
            canonical.join(suffix),
            suffix.to_owned(),
        ] {
            assert_eq!(
                resolve_target_output(repository, &input).unwrap(),
                canonical.join(suffix)
            );
            assert_eq!(
                resolve_windows_hosted_output(repository, &input).unwrap(),
                canonical.join(suffix)
            );
        }
    }
    for input in [
        unrelated.join(suffix),
        checkout.join(r"target2\report.json"),
        Path::new(r"target\..\target\report.json").to_owned(),
        checkout.join(r"target\report.json:stream"),
        checkout.join("target"),
    ] {
        assert!(
            resolve_target_output(&canonical, &input).is_err(),
            "{input:?}"
        );
        assert!(
            resolve_windows_hosted_output(&canonical, &input).is_err(),
            "{input:?}"
        );
    }
    assert!(!unrelated.join(suffix).exists());
    assert!(!canonical.join(r"target\new").exists());
}

#[test]
fn repository_file_identity_accepts_native_aliases_but_refuses_escape_and_streams() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().join("repo");
    let outside = fixture.path().join("outside.json");
    fs::create_dir(&root).unwrap();
    fs::write(&outside, "outside").unwrap();
    let ordinary = root.join("evidence.json");
    fs::write(&ordinary, "bound").unwrap();
    let canonical = root.canonicalize().unwrap();
    let file = ordinary.canonicalize().unwrap();
    for repository in [&root, &canonical] {
        for path in [
            ordinary.clone(),
            file.clone(),
            Path::new("evidence.json").to_owned(),
        ] {
            assert_eq!(
                resolve_repo_file(repository, &path, "fixture").unwrap(),
                file
            );
        }
        for path in [
            outside.clone(),
            Path::new("..\\outside.json").to_owned(),
            Path::new("evidence.json:stream").to_owned(),
            Path::new("C:evidence.json").to_owned(),
            Path::new("\\evidence.json").to_owned(),
        ] {
            assert!(
                resolve_repo_file(repository, &path, "fixture").is_err(),
                "{path:?}"
            );
        }
    }
}
