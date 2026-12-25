use super::*;
use std::{collections::BTreeMap, path::PathBuf};

type Files = BTreeMap<PathBuf, Vec<u8>>;

fn files(directory: &Path) -> Files {
    fn collect(root: &Path, current: &Path, found: &mut Files) {
        for entry in fs::read_dir(current).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                collect(root, &path, found);
            } else {
                found.insert(
                    path.strip_prefix(root).unwrap().into(),
                    fs::read(path).unwrap(),
                );
            }
        }
    }
    let mut found = Files::new();
    collect(directory, directory, &mut found);
    found
}

#[test]
fn configured_finish_preserves_unjournaled_reports_and_stops_retrying() {
    let directory = repository();
    let root = directory.path();
    let context = ResourceFinalizationContext {
        branch: "feature/finish-recovery-fixture".into(),
        worktree: root.join("removed-fixture-worktree").display().to_string(),
        base_branch: "develop".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/73".into(),
    };
    build_provider_bound_verified_source(root, &context);
    let active = root.join(".ai/work-items/active");
    let decisions = root.join(".ai/decisions");
    let evidence = root.join(".ai/evidence");
    let before = files(&active);
    let summary = format!("{WORK_ITEM_ID}.summary.json");
    assert_eq!(
        serde_json::from_slice::<Value>(&before[Path::new(&summary)]).unwrap()["state"],
        "checkpointed"
    );
    let runtime = runtime();
    finish_work_item_with_runtime(root, WORK_ITEM_ID, &runtime)
        .expect("ordinary configured positive control");
    let finished = files(&active);
    let json = PathBuf::from(format!("{WORK_ITEM_ID}.task-report.json"));
    let markdown = PathBuf::from(format!("{WORK_ITEM_ID}.task-report.md"));
    assert!(finished.contains_key(&json));
    assert!(finished.contains_key(&markdown));
    for artifact in [vec![&json], vec![&json, &markdown]] {
        for path in files(&active).keys() {
            if !before.contains_key(path) {
                fs::remove_file(active.join(path)).unwrap();
            }
        }
        for (path, bytes) in &before {
            fs::write(active.join(path), bytes).unwrap();
        }
        for path in artifact {
            fs::write(active.join(path), &finished[path]).unwrap();
        }
        let prefix = files(&active);
        let decisions_before = files(&decisions);
        let evidence_before = files(&evidence);
        for _ in 0..2 {
            let error = finish_work_item_with_runtime(root, WORK_ITEM_ID, &runtime)
                .expect_err("the reports alone do not own a durable finish intent");
            assert!(
                files(&active) == prefix,
                "must not rewrite the prior Outcome: {error}"
            );
            assert_eq!(files(&decisions), decisions_before);
            assert_eq!(files(&evidence), evidence_before);
            let error = error.to_string();
            assert!(
                error.contains("finish_unjournaled_report_preserved"),
                "{error}"
            );
            assert!(error.contains("work-item status"), "{error}");
            assert!(error.contains("Do not repeat finish"), "{error}");
        }
    }
    let prior_projection_repository = repository();
    let root = prior_projection_repository.path();
    build_provider_bound_verified_source_with_diagnostic(root, &context, true);
    let active = root.join(".ai/work-items/active");
    let projected = files(&active);
    let outcome: Value =
        serde_json::from_slice(&projected[Path::new(&format!("{WORK_ITEM_ID}.outcome.json"))])
            .unwrap();
    assert_eq!(outcome["state"], "checkpointed");
    assert_eq!(
        outcome["taskReportMarkdownDigest"],
        Digest::sha256_bytes(&projected[&markdown]).to_string()
    );
    fs::write(active.join(&markdown), b"mixed or unowned Markdown").unwrap();
    let ambiguous = files(&active);
    let error = finish_work_item_with_runtime(root, WORK_ITEM_ID, &runtime).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("finish_unjournaled_report_preserved"),
        "{error}"
    );
    assert_eq!(files(&active), ambiguous);
    fs::write(active.join(&markdown), &projected[&markdown]).unwrap();
    assert_eq!(
        finish_work_item_with_runtime(root, WORK_ITEM_ID, &runtime)
            .expect("legitimate current checkpointed projection may be replaced")
            .state,
        "finish_ready"
    );
}
