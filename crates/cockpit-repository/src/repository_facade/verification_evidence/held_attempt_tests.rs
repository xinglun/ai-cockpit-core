use super::*;
use std::io;

fn fixture(names: &[&str], check: impl FnOnce(&AttemptDirectory<'_>, &Path)) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let path = root.join(".ai/evidence");
    fs::create_dir_all(&path).unwrap();
    for name in names {
        fs::write(path.join(name), b"fixture\r\n").unwrap();
    }
    let root_dir = cap_std::fs::Dir::open_ambient_dir(root, cap_std::ambient_authority()).unwrap();
    let ai = open_cap_directory_nofollow_strict(&root_dir, ".ai", &root.join(".ai")).unwrap();
    let evidence = open_cap_directory_nofollow_strict(&ai, "evidence", &path).unwrap();
    check(
        &AttemptDirectory {
            root,
            root_dir: &root_dir,
            ai: &ai,
            evidence: &evidence,
        },
        &path,
    );
}

#[test]
fn empty_scan_has_no_match() {
    fixture(&[], |dir, path| {
        assert!(
            !dir.scan(path, |entries| {
                assert!(entries.next().is_none());
                Ok(false)
            })
            .unwrap()
        );
    });
}

#[test]
fn names_and_bytes_preserved() {
    fixture(&["ordinary sample"], |dir, path| {
        assert!(
            dir.scan(path, |entries| {
                let name = entries.next().unwrap()?;
                assert_eq!(name, "ordinary sample");
                let bytes = read_cap_file_nofollow_bounded(
                    dir.evidence,
                    name.to_str().unwrap(),
                    &path.join(&name),
                    4 * 1024 * 1024,
                )?;
                assert_eq!(bytes, b"fixture\r\n");
                Ok(true)
            })
            .unwrap()
        );
    });
}

#[test]
fn two_scans_start_at_first_entry() {
    fixture(&["one", "two"], |dir, path| {
        for _ in 0..2 {
            let mut seen = Vec::new();
            assert!(
                !dir.scan(path, |entries| {
                    for entry in entries {
                        seen.push(entry?);
                    }
                    Ok(false)
                })
                .unwrap()
            );
            seen.sort();
            assert_eq!(seen, ["one", "two"]);
        }
    });
}

#[test]
fn first_match_stops_stream() {
    fixture(&["one", "two"], |dir, path| {
        for choice in [true, false] {
            let mut seen = 0;
            let got = dir
                .scan(path, |entries| {
                    let _name = entries.next().unwrap()?;
                    seen += 1;
                    Ok(choice)
                })
                .unwrap();
            assert_eq!(got, choice);
            assert_eq!(seen, 1);
        }
    });
}

#[test]
fn entry_error_keeps_directory() {
    let dir = Path::new("fixture");
    let result = attempt_name(dir, Err(io::Error::other("original entry error")));
    assert!(
        matches!(result,Err(ObserverError::Read{path,source}) if path==dir && source.to_string()=="original entry error")
    );
}

#[test]
fn uncertain_chain_overrides_match() {
    for decision in [true, false] {
        let check = Err(ObserverError::State {
            path: "fixture".into(),
            message: "unconfirmed".into(),
        });
        assert!(
            matches!(finish_attempt_scan(Ok(decision),check),Err(ObserverError::State{message,..}) if message=="unconfirmed")
        );
    }
}

#[test]
fn scan_error_precedes_postcheck_error() {
    for check in [
        Ok(()),
        Err(ObserverError::State {
            path: "postcheck".into(),
            message: "unconfirmed".into(),
        }),
    ] {
        let scan = Err(ObserverError::Read {
            path: "scan".into(),
            source: io::Error::new(io::ErrorKind::InvalidData, "first scan error"),
        });
        assert!(matches!(
            finish_attempt_scan(scan, check),
            Err(ObserverError::Read { path, source })
                if path == Path::new("scan")
                    && source.kind() == io::ErrorKind::InvalidData
                    && source.to_string() == "first scan error"
        ));
    }
}

#[test]
fn confirmed_scan_preserves_both_results() {
    for matched in [true, false] {
        assert_eq!(finish_attempt_scan(Ok(matched), Ok(())).unwrap(), matched);
    }
}

#[test]
fn early_stop_then_complete_scan_uses_fresh_iterator() {
    fixture(&["one", "two"], |dir, path| {
        assert!(
            dir.scan(path, |entries| {
                let name = entries.next().expect("ordinary entry")?;
                assert!(name == "one" || name == "two");
                Ok(true)
            })
            .unwrap()
        );
        let mut seen = Vec::new();
        assert!(
            !dir.scan(path, |entries| {
                for entry in entries {
                    seen.push(entry?);
                }
                Ok(false)
            })
            .unwrap()
        );
        seen.sort();
        assert_eq!(seen, ["one", "two"]);
    });
}

#[test]
fn unconfirmed_held_directory_stops_before_inspection() {
    fixture(&["one"], |dir, path| {
        let other_path = dir.root.join(".ai/other-evidence");
        fs::create_dir(&other_path).unwrap();
        let other =
            open_cap_directory_nofollow_strict(dir.ai, "other-evidence", &other_path).unwrap();
        let unconfirmed = AttemptDirectory {
            root: dir.root,
            root_dir: dir.root_dir,
            ai: dir.ai,
            evidence: &other,
        };
        let mut inspected = false;
        let result = unconfirmed.scan(path, |_| {
            inspected = true;
            Ok(true)
        });
        assert!(!inspected);
        assert!(matches!(
            result,
            Err(ObserverError::State { path: reported, message })
                if reported == path && message == "historical evidence directory identity changed"
        ));
        assert_eq!(fs::read(path.join("one")).unwrap(), b"fixture\r\n");
    });
}
