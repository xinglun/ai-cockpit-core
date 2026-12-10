use super::withdrawn_status::{adapter_responses, adapter_runtime, namespace_bytes};
use super::*;

#[test]
fn read_only_status_confirms_archive_or_retirement_when_final_response_was_lost() {
    let binary = std::env::var_os("COCKPIT_TEST_TERMINAL_ARCHIVE_STATUS_BINARY").map(PathBuf::from);
    let runtime = binary
        .as_deref()
        .map(adapter_runtime)
        .unwrap_or_else(runtime);
    for retirement in [false, true] {
        let fixture = || {
            if retirement {
                let directory = archive_fixture_repository();
                start_work_item(
                    directory.path(),
                    WI,
                    "retire a synthetic work item",
                    "confirm the exact result after losing the reply",
                    &["src/**".into()],
                )
                .unwrap();
                directory
            } else if binary.is_some() {
                protected_archive_fixture_with_runtime(runtime.clone()).0
            } else {
                ordinary_archive_fixture()
            }
        };
        let route = if retirement {
            "retire"
        } else if binary.is_some() {
            "protected-archive"
        } else {
            "archive"
        };
        let pending_fixture = fixture();
        let pending_root = pending_fixture.path();
        let plan_relative =
            format!(".ai/locks/.cockpit-transactions/.{WI}.archive-publication.json");
        child_with_runtime(pending_root, "clear-pending", route, Some(&runtime));
        let pending_checkout = namespace_bytes(pending_root);
        assert!(
            pending_root.join(&plan_relative).is_file(),
            "the before-unlink process cut left the exact plan"
        );
        let pending =
            crate::work_item_status_snapshot_with_runtime(pending_root, WI, &runtime).unwrap();
        assert!(!pending.source_digests.contains_key("archiveManifest"));
        assert_eq!(namespace_bytes(pending_root), pending_checkout);

        let directory = fixture();
        let root = directory.path();
        let active_contract = root.join(format!(".ai/work-items/active/{WI}.contract.json"));
        let archived_contract = root.join(format!(".ai/work-items/archive/{WI}.contract.json"));
        let archived_manifest = root.join(format!(".ai/work-items/archive/{WI}.archive.json"));
        let original = fs::read(&active_contract).unwrap();
        let plan = root.join(plan_relative);
        child_with_runtime(root, "reply-lost-after-unlink", route, Some(&runtime));
        assert!(!plan.exists(), "the process actually passed unlink");
        assert!(!active_contract.exists());
        assert_eq!(fs::read(&archived_contract).unwrap(), original);
        let expected = Digest::sha256_bytes(&fs::read(&archived_manifest).unwrap());
        let expected_receipt = if retirement {
            let relative = PathBuf::from(format!(".ai/decisions/{WI}.retirement.json"));
            let exact = read_json(&root.join(&relative)).unwrap();
            let digest = cockpit_protocol::digest_json(&exact).unwrap();
            assert!(
                crate::retirement_receipt_projection(root, WI, &relative, digest.as_str()).unwrap()
            );
            assert!(
                !crate::retirement_receipt_projection(
                    root,
                    WI,
                    &relative,
                    Digest::sha256_bytes(b"wrong durable receipt").as_str(),
                )
                .unwrap()
            );
            Some(digest)
        } else {
            None
        };
        let baseline = namespace_bytes(root);
        for _ in 0..2 {
            let status = crate::work_item_status_snapshot_with_runtime(root, WI, &runtime).unwrap();
            assert_eq!(
                status.source_digests.get("archiveManifest"),
                Some(&expected)
            );
            assert_eq!(
                status.source_digests.get("retirementReceipt"),
                expected_receipt.as_ref()
            );
            if retirement {
                assert_eq!(status.completion_domains["verification"], "not_verified");
                assert_eq!(status.safe_actions, ["refresh_status", "stop"]);
            }
            assert!(
                !status
                    .diagnostics
                    .iter()
                    .any(|line| line.contains("all cleanup completed"))
            );
            assert_eq!(
                status.lifecycle_phase,
                if retirement { "retired" } else { "archived" }
            );
            assert!(
                status
                    .diagnostics
                    .iter()
                    .any(|line| line.contains("terminal_archive_result_verified"))
            );
            assert_eq!(namespace_bytes(root), baseline);
        }
        if let Some(binary) = &binary {
            for payload in adapter_responses(binary, root) {
                assert_eq!(
                    payload["lifecyclePhase"],
                    if retirement { "retired" } else { "archived" },
                    "{payload}"
                );
                assert_eq!(
                    payload["sourceDigests"]["archiveManifest"],
                    expected.to_string(),
                    "{payload}"
                );
                if let Some(receipt) = &expected_receipt {
                    assert_eq!(
                        payload["sourceDigests"]["retirementReceipt"],
                        receipt.to_string(),
                        "{payload}"
                    );
                    assert_eq!(
                        payload["completionDomains"]["verification"], "not_verified",
                        "{payload}"
                    );
                }
                assert!(
                    payload["diagnostics"]
                        .to_string()
                        .contains("terminal_archive_result_verified"),
                    "{payload}"
                );
                assert!(payload.get("outcomeDelivery").is_none(), "{payload}");
            }
            assert_eq!(namespace_bytes(root), baseline);
        }
        let active_summary = root.join(format!(".ai/work-items/active/{WI}.summary.json"));
        fs::write(&active_summary, b"unexpected surviving original fixture").unwrap();
        let unexpected = namespace_bytes(root);
        let status = crate::work_item_status_snapshot_with_runtime(root, WI, &runtime);
        let error = status.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("terminal_archive_result_unconfirmed"),
            "{retirement}: {error}"
        );
        assert_eq!(namespace_bytes(root), unexpected);
        fs::remove_file(active_summary).unwrap();
        let target = if retirement {
            root.join(format!(".ai/decisions/{WI}.retirement.json"))
        } else {
            archived_manifest.clone()
        };
        let mut damaged = fs::read(&target).unwrap();
        damaged.extend_from_slice(b"x");
        fs::write(&target, &damaged).unwrap();
        let damaged_checkout = namespace_bytes(root);
        let status = crate::work_item_status_snapshot_with_runtime(root, WI, &runtime);
        let error = status.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("terminal_archive_result_unconfirmed"),
            "{retirement}: {error}"
        );
        assert_eq!(namespace_bytes(root), damaged_checkout);
    }
}
