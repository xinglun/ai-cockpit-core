use cockpit_core::Digest;
use cockpit_protocol::RuntimeContext;
use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn mcp_unprepared_start_activates_initial_sources_without_amending_existing_declaration() {
    let id = "WI-MCP-ACTIVATION-SOURCES";
    let source = "README.md:initial source";
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"synthetic MCP activation sources"),
    };
    for existing_sources in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        fs::write(root.join("README.md"), "synthetic activation baseline\n").unwrap();
        for args in [
            vec!["init", "-q", "-b", "main"],
            vec!["add", "README.md"],
            vec![
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "synthetic baseline",
            ],
        ] {
            let output = Command::new("git")
                .args(args)
                .current_dir(&root)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        }
        cockpit_repository::attach(&root).unwrap();
        cockpit_repository::scaffold_work_item(&root, id, "implementation").unwrap();

        let active = root.join(".ai/work-items/active");
        let contract_path = active.join(format!("{id}.contract.json"));
        let summary_path = active.join(format!("{id}.summary.json"));
        let origin_path = root.join(format!(".git/cockpit-scaffold-finish-{id}.json"));
        let read = |path: &std::path::Path| fs::read(path).unwrap();
        let json_bytes = |value: &Value| serde_json::to_vec_pretty(value).unwrap();
        if existing_sources {
            let mut origin: Value = serde_json::from_slice(&read(&origin_path)).unwrap();
            assert_eq!(origin["contract"]["authority"], "unknown");
            origin["contract"]["sources"] = json!([source]);
            let mut declaration = origin["contract"].clone();
            declaration.as_object_mut().unwrap().remove("createdAt");
            origin["declarationDigest"] =
                json!(cockpit_protocol::digest_json(&declaration).unwrap());
            fs::write(&contract_path, json_bytes(&origin["contract"])).unwrap();
            fs::write(&origin_path, json_bytes(&origin)).unwrap();
        }
        let before_contract = read(&contract_path);
        let before_summary = read(&summary_path);
        let before_origin = read(&origin_path);
        let contract: Value = serde_json::from_slice(&before_contract).unwrap();
        let summary: Value = serde_json::from_slice(&before_summary).unwrap();
        assert_eq!(contract["state"], "not_ready");
        assert_eq!(summary["state"], "not_ready");
        assert_eq!(
            contract["sources"],
            if existing_sources {
                json!([source])
            } else {
                json!([])
            }
        );

        let call = |sources| {
            cockpit_mcp::handle_request_for_repo(
                &json!({"jsonrpc":"2.0","id":910,"method":"tools/call","params":{
                    "name":"work_item_start","arguments":{"deliverable":"repository_work",
                        "workItemId":id,"intent":"activate original scaffold","goal":"preserve source declaration",
                        "scope":["README.md"],"authority":"authorized","prepare":false,"sources":sources
                    }
                }}),
                &root,
                &runtime,
            )
        };
        if existing_sources {
            let denied = call(json!([source, "README.md:unrecorded append"]));
            assert_eq!(denied["result"]["isError"], true, "{denied:#}");
            assert!(
                denied
                    .to_string()
                    .contains("activation source references differ"),
                "{denied:#}"
            );
            assert_eq!(read(&contract_path), before_contract);
            assert_eq!(read(&summary_path), before_summary);
            assert_eq!(read(&origin_path), before_origin);
        }

        let accepted = call(json!([source]));
        assert_eq!(accepted["result"]["isError"], false, "{accepted:#}");
        let result = &accepted["result"]["structuredContent"];
        assert_eq!(result["state"], "implementation_active");
        for field in ["sourceAmendment", "checkpoint", "preflight"] {
            assert!(
                result.get(field).is_some_and(Value::is_null),
                "{field}: {result:#}"
            );
        }
        let activated: Value = serde_json::from_slice(&read(&contract_path)).unwrap();
        let activated_summary: Value = serde_json::from_slice(&read(&summary_path)).unwrap();
        assert_eq!(activated["workItemId"], id);
        assert_eq!(activated["sources"], json!([source]));
        assert_eq!(activated_summary["state"], "implementation_active");
        assert_eq!(read(&origin_path), before_origin);
        assert!(
            !root
                .join(format!(".ai/evidence/{id}.contract-amendments"))
                .exists()
        );
    }
}
