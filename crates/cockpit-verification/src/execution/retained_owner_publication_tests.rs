use super::{process_cleanup_mailbox_path, request_process_cleanup_from_owner};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};

#[test]
fn exact_retained_owner_publication_resumes_without_inventing_completion() {
    fn write_record(path: &Path, record: &Value) {
        let mut file = fs::File::create(path).expect("create fixture record");
        serde_json::to_writer(&mut file, record).expect("write fixture record");
        file.sync_all().expect("persist fixture record");
    }

    let root = tempfile::tempdir().expect("synthetic repository");
    let (work_item_id, execution_id, node_id, process_id) = ("WI-PORTABLE", "exec", "node", 1234);
    let mailbox = process_cleanup_mailbox_path(root.path(), work_item_id, execution_id, node_id);
    fs::create_dir_all(&mailbox).expect("synthetic mailbox");
    let ready = mailbox.join("ready.json");
    let prepared = mailbox.join("request.json");
    let marker = mailbox.join("request.ready");
    let response = mailbox.join("response.json");
    let binding = json!({
        "schemaVersion": 1,
        "workItemId": work_item_id,
        "executionId": execution_id,
        "nodeId": node_id,
        "processId": process_id,
    });
    let request = || {
        request_process_cleanup_from_owner(
            root.path(),
            work_item_id,
            execution_id,
            node_id,
            process_id,
            Duration::ZERO,
        )
    };
    assert!(request().is_none());
    assert!(!prepared.exists());
    assert!(!marker.exists());

    write_record(&ready, &binding);
    let mut wrong = binding.clone();
    wrong["executionId"] = json!("different");
    write_record(&prepared, &wrong);
    let wrong_bytes = fs::read(&prepared).expect("read mismatched fixture");
    assert!(request().is_none());
    assert_eq!(fs::read(&prepared).expect("preserve mismatch"), wrong_bytes);
    assert!(!marker.exists());

    write_record(&prepared, &binding);
    let exact_bytes = fs::read(&prepared).expect("read durable prepared request");
    assert!(request().is_none(), "publication is not owner completion");
    assert!(
        fs::symlink_metadata(&marker)
            .expect("published marker")
            .is_file()
    );
    assert_eq!(
        fs::read(&prepared).expect("preserve exact request"),
        exact_bytes
    );
    assert!(!response.exists());

    fs::remove_file(&marker).expect("remove marker in synthetic completed fixture");
    let mut recorded = binding;
    recorded["state"] = json!("unknown");
    recorded["descendantClosure"] = json!("unknown");
    write_record(&response, &recorded);
    assert_eq!(request(), Some(recorded));
    assert!(
        !marker.exists(),
        "an already recorded response must not republish"
    );
    assert_eq!(
        fs::read(&prepared).expect("preserve request on replay"),
        exact_bytes
    );
}
