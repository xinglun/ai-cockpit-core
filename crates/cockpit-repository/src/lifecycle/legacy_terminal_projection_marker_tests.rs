use super::*;
use serde_json::{Value, json};
use tempfile::tempdir;

#[derive(Clone, Copy, Debug)]
enum Marker {
    Manifest(&'static str),
    SummaryPolicy,
    SummaryFinishBinding,
    SummaryPredecessors,
    OutcomeReport,
    OutcomeJsonDigest,
    OutcomeMarkdownDigest,
    DeclaredEventBinding,
    UnmanifestedEventBinding,
    UnmanifestedJsonReport,
    UnmanifestedMarkdownReport,
}

fn values() -> (Value, Value, Value) {
    (
        json!({"files": {}}),
        json!({"lifecycleFacts": {}}),
        json!({}),
    )
}

fn assert_rejected(marker: Marker) {
    let root = tempdir().expect("temporary legacy archive root");
    let archive = root.path().join(".ai/work-items/archive");
    fs::create_dir_all(&archive).expect("create archive directory");
    let (mut manifest, mut summary, mut outcome) = values();
    let successor_id = "WI-LEGACY-MARKER-TEST";
    let mut declared_events = None;

    match marker {
        Marker::Manifest(key) => {
            manifest["files"][key] = json!("marker");
        }
        Marker::SummaryPolicy => {
            summary["taskOutcomeProjectionPolicy"] = json!({});
        }
        Marker::SummaryFinishBinding => {
            summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"] = json!({});
        }
        Marker::SummaryPredecessors => {
            summary["lifecycleFacts"]["taskOutcomeProjectionPredecessors"] = json!([]);
        }
        Marker::OutcomeReport => {
            outcome["taskOutcomeReport"] = json!({});
        }
        Marker::OutcomeJsonDigest => {
            outcome["taskReportDigest"] = json!("sha256:marker");
        }
        Marker::OutcomeMarkdownDigest => {
            outcome["taskReportMarkdownDigest"] = json!("sha256:marker");
        }
        Marker::DeclaredEventBinding => {
            declared_events = Some(br#"{"projectionBinding":null}"#.as_slice());
        }
        Marker::UnmanifestedEventBinding => {
            fs::write(
                archive.join(format!("{successor_id}.events.jsonl")),
                br#"{"projectionBinding":null}"#,
            )
            .expect("write unmanifested event stream");
        }
        Marker::UnmanifestedJsonReport => {
            fs::write(
                archive.join(format!("{successor_id}.task-report.json")),
                b"{}",
            )
            .expect("write unmanifested JSON report");
        }
        Marker::UnmanifestedMarkdownReport => {
            fs::write(
                archive.join(format!("{successor_id}.task-report.md")),
                b"# Report\n",
            )
            .expect("write unmanifested Markdown report");
        }
    }

    let result = reject_current_task_outcome_markers_in_legacy_archive(
        root.path(),
        successor_id,
        &manifest,
        &summary,
        &outcome,
        declared_events,
    );
    assert!(
        result.is_err(),
        "legacy lane accepted current marker {marker:?}"
    );
}

#[test]
fn legacy_lane_rejects_each_current_task_outcome_marker_and_residual_artifact() {
    for marker in [
        Marker::Manifest("taskReportPath"),
        Marker::Manifest("taskReportDigest"),
        Marker::Manifest("taskReportMarkdownPath"),
        Marker::Manifest("taskReportMarkdownDigest"),
        Marker::SummaryPolicy,
        Marker::SummaryFinishBinding,
        Marker::SummaryPredecessors,
        Marker::OutcomeReport,
        Marker::OutcomeJsonDigest,
        Marker::OutcomeMarkdownDigest,
        Marker::DeclaredEventBinding,
        Marker::UnmanifestedEventBinding,
        Marker::UnmanifestedJsonReport,
        Marker::UnmanifestedMarkdownReport,
    ] {
        assert_rejected(marker);
    }
}

#[test]
fn marker_free_legacy_lane_remains_readable() {
    let root = tempdir().expect("temporary legacy archive root");
    let archive = root.path().join(".ai/work-items/archive");
    fs::create_dir_all(&archive).expect("create archive directory");
    let (manifest, summary, outcome) = values();
    reject_current_task_outcome_markers_in_legacy_archive(
        root.path(),
        "WI-LEGACY-MARKER-TEST",
        &manifest,
        &summary,
        &outcome,
        None,
    )
    .expect("marker-free historical archive remains eligible for legacy validation");
}
