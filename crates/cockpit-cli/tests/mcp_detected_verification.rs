use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

fn publish_fixture_commit(root: &Path) {
    git(
        root,
        &[
            "add",
            "src/lib.rs",
            "Cargo.toml",
            "Cargo.lock",
            ".gitignore",
        ],
    );
    git(
        root,
        &[
            "-c",
            "user.name=Synthetic",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "Synthetic Cargo verification input",
        ],
    );
}

fn run_detected_verification(root: &Path, arguments: Value) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["mcp", "--repo"])
        .arg(root)
        .env("CARGO_NET_OFFLINE", "true")
        .env("CARGO_TARGET_DIR", root.join("target"))
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        child.stdin.take().unwrap(),
        "{}",
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
               "params":{"name":"verify","arguments":arguments}})
    )
    .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["result"]["isError"], false, "{response}");
    response["result"]["structuredContent"].clone()
}

#[test]
fn mcp_detected_cargo_test_reports_success_without_minting_unproved_reuse() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join(".gitignore"), "target/\n").unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"mcp-detected-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(
        root.join("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = \"mcp-detected-fixture\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    let source = root.join("src/lib.rs");
    fs::write(
        &source,
        "#[test]\nfn ordinary() { assert_eq!(2 + 2, 4); }\n",
    )
    .unwrap();
    git(&root, &["init", "-q"]);
    publish_fixture_commit(&root);

    cockpit_repository::attach(&root).unwrap();
    cockpit_repository::confirm_profile_update(
        &root,
        "cargo",
        &["test".into(), "--locked".into(), "--workspace".into()],
    )
    .unwrap();

    let plan = run_detected_verification(&root, json!({"planOnly":true}));
    assert_eq!(plan["processesSpawned"], 0, "{plan}");
    assert_eq!(plan["nodesToExecute"], 1, "{plan}");
    assert_eq!(plan["nodesReused"], 0, "{plan}");
    assert_eq!(plan["requests"][0]["program"], "cargo", "{plan}");
    assert_eq!(
        plan["requests"][0]["args"],
        json!(["test", "--locked", "--workspace"]),
        "{plan}"
    );

    let run_once = || {
        let execution = run_detected_verification(&root, json!({}));
        assert_eq!(execution["passed"], true, "{execution}");
        assert_eq!(execution["processesSpawned"], 1, "{execution}");
        assert_eq!(execution["nodesReused"], 0, "{execution}");
        assert_eq!(
            execution["executionRecords"][0]["exitCode"], 0,
            "{execution}"
        );
        execution
    };
    let first = run_once();
    #[cfg(target_os = "macos")]
    {
        assert_eq!(
            plan["plannedNodes"][0]["reuseAuthorization"], "authorized",
            "{plan}"
        );
        for execution in [first, run_once()] {
            assert_eq!(
                execution["executionRecords"][0]["unmanagedDescendantsUnproved"], true,
                "{execution}"
            );
            assert!(
                execution["results"][0]["receiptId"].is_null(),
                "{execution}"
            );
            assert_eq!(execution["receiptCandidates"], json!([]), "{execution}");
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let receipt_id = &first["results"][0]["receiptId"];
        assert!(
            receipt_id.is_null() || receipt_id.as_str().is_some_and(|id| !id.is_empty()),
            "{first}"
        );
        if let Some(receipt_id) = receipt_id.as_str() {
            assert_eq!(
                plan["plannedNodes"][0]["reuseAuthorization"], "authorized",
                "{plan}"
            );
            let second = run_detected_verification(&root, json!({}));
            assert_eq!(second["passed"], true, "{second}");
            assert_eq!(second["processesSpawned"], 0, "{second}");
            assert_eq!(second["nodesReused"], 1, "{second}");
            assert_eq!(second["results"][0]["receiptId"], receipt_id, "{second}");
        }
    }
}
