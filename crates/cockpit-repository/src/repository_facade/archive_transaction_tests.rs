use super::*;

#[test]
fn archive_unavailable_usage_capture_rejects_post_plan_report_substitution() {
    let directory = tempfile::tempdir().expect("archive transaction fixture");
    let root = fs::canonicalize(directory.path()).expect("fixture root identity");
    let id = "WI-ARCHIVE-UNAVAILABLE";
    let capture = BoundUnavailableUsageCapture {
        report_json: b"producer report".to_vec(),
        report_markdown: b"producer Markdown".to_vec(),
    };
    let active = root.join(".ai/work-items/active");
    let archive = root.join(".ai/work-items/archive");
    fs::create_dir_all(&active).expect("active");
    fs::create_dir_all(&archive).expect("archive");
    let pending: Vec<_> = capture
        .artifacts()
        .into_iter()
        .map(|(name, bytes)| {
            let leaf = format!("{id}.{name}");
            let source = active.join(&leaf);
            fs::write(&source, bytes).expect("planned exact report");
            (
                name.into(),
                name.into(),
                source,
                archive.join(&leaf),
                bytes.to_vec(),
                bytes.to_vec(),
            )
        })
        .collect();
    let replaced = active.join(format!("{id}.task-report.json"));
    let changed = b"replaced report";
    assert_eq!(changed.len(), capture.report_json.len());
    fs::write(&replaced, changed).expect("substitute after archive plan");
    let moved = move_archive_artifacts(&pending, |source, target, _, _| {
        fs::rename(source, target).map_err(|source| ObserverError::Read {
            path: target.to_path_buf(),
            source,
        })
    })
    .expect("pathname relocation succeeds even after the substitution");
    let error = capture
        .verify_archive_install(&root, id)
        .expect_err("moved bytes must still be exactly what finish bound");
    assert!(
        error.to_string().contains("verified finish bytes"),
        "{error}"
    );
    rollback_archive_artifacts(&moved).expect("restore split archive");
    assert_eq!(
        fs::read(replaced).expect("changed source preserved"),
        changed
    );
    assert_eq!(fs::read_dir(archive).expect("empty archive").count(), 0);
}

#[test]
fn archive_install_failure_restores_prior_split_artifacts() {
    let directory = tempfile::tempdir().expect("transaction fixture directory");
    let active = directory.path().join("active");
    let archive = directory.path().join("archive");
    fs::create_dir_all(&active).expect("active directory");
    fs::create_dir_all(&archive).expect("archive directory");

    let first_source = active.join("contract.json");
    let first_target = archive.join("contract.json");
    let first_bytes = b"original contract".to_vec();
    fs::write(&first_source, &first_bytes).expect("first source artifact");

    let second_source = active.join("summary.json");
    let second_target = archive.join("summary.json");
    let second_original = b"active summary".to_vec();
    let second_normalized = b"normalized summary".to_vec();
    fs::write(&second_source, &second_original).expect("second source artifact");

    let third_source = active.join("outcome.json");
    let third_target = archive.join("outcome.json");
    let third_bytes = b"active outcome".to_vec();
    fs::write(&third_source, &third_bytes).expect("third source artifact");

    let pending = vec![
        (
            "contract".into(),
            "contract.json".into(),
            first_source.clone(),
            first_target.clone(),
            first_bytes.clone(),
            first_bytes.clone(),
        ),
        (
            "summary".into(),
            "summary.json".into(),
            second_source.clone(),
            second_target.clone(),
            second_original.clone(),
            second_normalized,
        ),
        (
            "outcome".into(),
            "outcome.json".into(),
            third_source.clone(),
            third_target.clone(),
            third_bytes.clone(),
            third_bytes.clone(),
        ),
    ];
    let mut writes = 0;
    let error = move_archive_artifacts(&pending, |source, target, original, normalized| {
        writes += 1;
        if writes == 3 {
            return Err(ObserverError::State {
                path: target.into(),
                message: "injected archive install failure".into(),
            });
        }
        if original == normalized {
            fs::rename(source, target).map_err(|source| ObserverError::Read {
                path: target.into(),
                source,
            })
        } else {
            atomic_write(target, normalized)
        }
    })
    .expect_err("the third install fails after two prior artifact moves");
    assert!(
        error
            .to_string()
            .contains("injected archive install failure")
    );

    assert_eq!(
        fs::read(&first_source).expect("first source restored"),
        first_bytes
    );
    assert!(!first_target.exists(), "first archive target rolled back");
    assert_eq!(
        fs::read(&second_source).expect("second source preserved"),
        second_original
    );
    assert!(!second_target.exists(), "normalized target rolled back");
    assert_eq!(
        fs::read(&third_source).expect("failed source untouched"),
        third_bytes
    );
    assert!(!third_target.exists(), "failed target was never installed");
}

type PendingArchiveArtifact = (String, String, PathBuf, PathBuf, Vec<u8>, Vec<u8>);

type MovedArchiveArtifact = (PathBuf, PathBuf, Vec<u8>, bool);

fn rollback_archive_artifacts(moved: &[MovedArchiveArtifact]) -> Result<(), String> {
    let mut failures = Vec::new();
    for (source, target, original, normalized) in moved.iter().rev() {
        if *normalized {
            if let Err(error) = fs::remove_file(target)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                failures.push(format!("remove {}: {error}", target.display()));
            }
            if let Err(error) = atomic_write(source, original) {
                failures.push(format!("restore {}: {error}", source.display()));
            }
        } else if let Err(error) = fs::rename(target, source) {
            failures.push(format!("restore {}: {error}", source.display()));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; "))
    }
}

fn move_archive_artifacts(
    pending: &[PendingArchiveArtifact],
    mut install: impl FnMut(&Path, &Path, &[u8], &[u8]) -> Result<(), ObserverError>,
) -> Result<Vec<MovedArchiveArtifact>, ObserverError> {
    let mut moved = Vec::new();
    for (_, _, source, target, source_bytes, archived_bytes) in pending {
        let normalized = source_bytes != archived_bytes;
        if let Err(error) = install(source, target, source_bytes, archived_bytes) {
            return match rollback_archive_artifacts(&moved) {
                Ok(()) => Err(error),
                Err(rollback_error) => Err(ObserverError::State {
                    path: source.clone(),
                    message: format!(
                        "archive install failed: {error}; rollback failed: {rollback_error}"
                    ),
                }),
            };
        }
        moved.push((
            source.clone(),
            target.clone(),
            source_bytes.clone(),
            normalized,
        ));
    }
    Ok(moved)
}
