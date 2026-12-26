use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

mod common;
#[path = "observe_fixture/rule_authority.rs"]
mod rule_authority;

static NEXT_REPOSITORY_ID: AtomicU64 = AtomicU64::new(0);

#[test]
fn observe_returns_languages_build_systems_and_evolution() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "cockpit-observe-cli-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("directory");
    fs::write(
        directory.join("Cargo.toml"),
        "[package]\nname='fixture'\nversion='0.1.0'\nedition='2024'\n",
    )
    .expect("cargo");
    fs::write(directory.join("lib.rs"), "pub fn value() -> u8 { 1 }\n").expect("source");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    assert!(
        Command::new("git")
            .args(["add", "--", "lib.rs"])
            .current_dir(&directory)
            .status()
            .expect("track source")
            .success()
    );
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["observe", "--repo"])
        .arg(&directory)
        .output()
        .expect("observe");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(
        json["governanceAssurance"],
        serde_json::json!({
            "assurance": "unsupported",
            "projectRulesCanBeEnabled": false,
            "protectedAction": {
                "disposition": "denied",
                "reason": "enforcement_unavailable",
                "nextAction": "use_enforced_path"
            }
        })
    );
    assert!(
        json["languages"]
            .as_array()
            .expect("languages")
            .iter()
            .any(|value| value == "Rust")
    );
    assert!(
        json["buildSystems"]
            .as_array()
            .expect("build systems")
            .iter()
            .any(|value| value == "Cargo")
    );
    rule_authority::assert_local_governance_cannot_inject_launcher_authority(
        &directory,
        env!("CARGO_BIN_EXE_ai-cockpit"),
    );
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn observe_accepts_the_attached_profile_wrapper() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "cockpit-observe-attached-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("directory");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let attach = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(&directory)
        .output()
        .expect("attach");
    assert!(
        attach.status.success(),
        "attach failed: {}",
        String::from_utf8_lossy(&attach.stderr)
    );
    let observe = Command::new(binary)
        .args(["observe", "--repo"])
        .arg(&directory)
        .output()
        .expect("observe");
    assert!(
        observe.status.success(),
        "observe failed: {}",
        String::from_utf8_lossy(&observe.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&observe.stdout).expect("JSON");
    assert!(json.get("evolution").is_some());
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn bounded_profile_scan_adopts_unrecognized_stack_without_executing_discovery() {
    let fixture = tempfile::tempdir().expect("fixture");
    let root = fixture.path().join("project");
    fs::create_dir_all(&root).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    git(&["init", "-q"]);
    git(&["config", "user.name", "Fixture"]);
    git(&["config", "user.email", "fixture@example.invalid"]);
    fs::write(
        root.join(".gitignore"),
        "node_modules/\n/playwright.config.ts\n",
    )
    .unwrap();
    fs::write(root.join("main.dart"), "void main() {}\n").unwrap();
    fs::write(root.join("tracked.dart"), "void other() {}\n").unwrap();
    git(&["add", "--", ".gitignore", "main.dart", "tracked.dart"]);
    git(&[
        "commit",
        "-qm",
        "tracked project with no supported build manifest",
    ]);
    let generated = root.join("node_modules/generated");
    fs::create_dir_all(&generated).unwrap();
    for i in 0..256 {
        fs::write(generated.join(format!("authorization-{i}.py")), "generated").unwrap();
    }
    let outside = fixture.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("payment.go"), "package external").unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, root.join("external")).unwrap();
        git(&["add", "--", "external"]);
        fs::write(outside.join("Cargo.toml"), "[package]\nname='external'\n").unwrap();
        std::os::unix::fs::symlink(outside.join("Cargo.toml"), root.join("Cargo.toml")).unwrap();
    }
    #[cfg(unix)]
    {
        fs::write(root.join(".gitattributes"), "tracked.dart filter=trap\n").unwrap();
        git(&["add", "--", ".gitattributes"]);
        git(&[
            "config",
            "filter.trap.clean",
            "touch .git/unexpected-profile-filter; cat",
        ]);
        fs::write(root.join("tracked.dart"), "void alter() {}\n").unwrap();
    }
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let run = |args: &[&str]| -> serde_json::Value {
        let output = Command::new(binary)
            .args(args)
            .arg("--repo")
            .arg(&root)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    };
    assert!(!root.join(".ai").exists());
    let observed = run(&["observe"]);
    assert_eq!(observed["languages"], serde_json::json!([]));
    assert_eq!(observed["buildSystems"], serde_json::json!([]));
    assert_eq!(observed["qualityCommands"], serde_json::json!([]));
    assert_eq!(observed["criticalDomains"], serde_json::json!([]));
    assert_eq!(observed["filesRead"], 0);
    assert!(!root.join(".ai").exists());
    let attached = run(&["attach"]);
    assert_eq!(attached["state"], "calibration_required");
    assert!(
        attached["repositoryId"]
            .as_str()
            .is_some_and(|id| id.starts_with("sha256:"))
    );
    assert_eq!(attached["tests"], serde_json::json!([]));
    for artifact in [
        ".ai/cockpit.toml",
        ".ai/project.json",
        ".ai/agent-interface.json",
    ] {
        assert!(root.join(artifact).is_file(), "{artifact}");
    }
    let template = root.join(".ai/rules.template.toml");
    let template_bytes =
        fs::read(&template).expect("new CLI attachment must provide inert rules template");
    let proposal = cockpit_repository::governance::project_rule_draft::review_cases::ProjectRuleReviewCases::parse_exact_candidate(&template_bytes).unwrap();
    assert_eq!(proposal.rules().rules().len(), 0);
    assert!(!root.join(".ai/governance/rules.toml").exists());
    let mcp_observe = || {
        let mut child = Command::new(binary)
            .args(["mcp", "--repo"])
            .arg(&root)
            .current_dir(&root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start MCP stdio");
        writeln!(
            child.stdin.take().unwrap(),
            "{}",
            serde_json::json!({
                "jsonrpc":"2.0", "id":1, "method":"tools/call",
                "params":{"name":"repository_observe", "arguments":{}}
            })
        )
        .unwrap();
        let response = child.wait_with_output().unwrap();
        assert!(response.status.success(), "{response:?}");
        let json: serde_json::Value = serde_json::from_slice(&response.stdout).unwrap();
        assert_eq!(json["result"]["isError"], false, "{json}");
        json["result"]["structuredContent"].clone()
    };
    let structured = mcp_observe();
    assert_eq!(fs::read(&template).unwrap(), template_bytes);
    assert!(!root.join(".ai/governance/rules.toml").exists());

    let user_template = b"# Maintainer-owned local template; not an active rule\n";
    fs::write(&template, user_template).unwrap();
    let user_config_path = root.join(".ai/cockpit.toml");
    let mut user_config = fs::read(&user_config_path).unwrap();
    user_config.extend_from_slice(
        b"\n# Maintainer-owned limits\n[file_size]\nred_action = \"block\"\n[file_size.source]\nyellow_bytes = 10000\nred_bytes = 20000\n[file_size.documentation]\nyellow_bytes = 5000\nred_bytes = 10000\n",
    );
    fs::write(&user_config_path, &user_config).unwrap();
    let _ = run(&["attach"]);
    assert_eq!(fs::read(&user_config_path).unwrap(), user_config);
    assert_eq!(fs::read(&template).unwrap(), user_template);
    assert!(!root.join(".ai/governance/rules.toml").exists());

    assert_eq!(structured["snapshot"]["kind"], "profile_inventory");
    assert!(structured["snapshot"].get("treeDigest").is_none());
    assert_eq!(
        structured["observation"]["snapshotDigest"],
        observed["snapshotDigest"]
    );
    for field in [
        "languages",
        "buildSystems",
        "filesRead",
        "criticalDomains",
        "skippedConfiguration",
    ] {
        assert_eq!(observed[field], structured["observation"][field], "{field}");
    }
    assert!(!root.join(".git/unexpected-profile-filter").exists());
    #[cfg(unix)]
    {
        assert_eq!(
            observed["skippedConfiguration"],
            serde_json::json!(["Cargo.toml"])
        );
        fs::remove_file(root.join("Cargo.toml")).unwrap();
        git(&["config", "--unset", "filter.trap.clean"]);
    }

    fs::write(
        root.join("playwright.config.ts"),
        "throw new Error('not a probe');\n",
    )
    .unwrap();
    let proposal = run(&["profile", "propose"]);
    assert_eq!(proposal["formalBaselineChanged"], false);
    assert_eq!(proposal["proposal"]["candidate"], "playwright.config.ts");
    let configured = run(&["observe"]);
    assert_eq!(configured["filesRead"], 1);
    assert_ne!(configured["snapshotDigest"], observed["snapshotDigest"]);

    git(&["add", "--", "tracked.dart"]);
    git(&[
        "commit",
        "--allow-empty",
        "-qm",
        "settle synthetic profile inputs",
    ]);
    let calibrated = run(&[
        "profile",
        "confirm",
        "--program",
        "git",
        "--args",
        "rev-parse,--is-inside-work-tree",
    ]);
    assert_eq!(calibrated["state"], "calibrated");
    let blocked_root = fixture.path().join("template-obstruction");
    let blocked_path = blocked_root.join(".ai/rules.template.toml");
    #[cfg(unix)]
    let outside_rule = {
        fs::create_dir_all(blocked_root.join(".ai")).unwrap();
        let outside_rule = fixture.path().join("untouched.toml");
        fs::write(&outside_rule, b"untouched").unwrap();
        std::os::unix::fs::symlink(&outside_rule, &blocked_path).unwrap();
        outside_rule
    };
    #[cfg(not(unix))]
    fs::create_dir_all(&blocked_path).unwrap();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&blocked_root)
            .status()
            .unwrap()
            .success()
    );
    let blocked = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(&blocked_root)
        .env("AI_COCKPIT_LANGUAGE", "en")
        .output()
        .unwrap();
    assert!(blocked.status.success(), "{blocked:?}");
    assert!(
        String::from_utf8_lossy(&blocked.stderr).contains("optional rule template was not written")
    );
    #[cfg(unix)]
    {
        assert_eq!(fs::read_link(&blocked_path).unwrap(), outside_rule);
        assert_eq!(fs::read(outside_rule).unwrap(), b"untouched");
    }
    #[cfg(not(unix))]
    assert!(blocked_path.is_dir());
    assert!(blocked_root.join(".ai/cockpit.toml").is_file());
    assert!(!blocked_root.join(".ai/governance/rules.toml").exists());

    let id = "WI-PROFILE-SCAN";
    run(&[
        "start",
        "--deliverable",
        "repository_work",
        "--id",
        id,
        "--intent",
        "adopt tracked project",
        "--goal",
        "run the explicitly approved project command",
        "--scope",
        "main.dart",
        "--authority",
        "authorized",
        "--acceptance",
        "project command completes",
        "--required-evidence",
        "verification",
        "--verification",
        "git rev-parse --is-inside-work-tree",
    ]);
    common::plan(binary, &root, id);
    let contract = ".ai/work-items/active/WI-PROFILE-SCAN.contract.json";
    run(&["preflight", "--contract", contract]);
    run(&["checkpoint", "--id", id]);
    let verification = run(&["verify", "--work-item", id]);
    assert_eq!(verification["passed"], true, "{verification}");
    assert_eq!(verification["processesSpawned"], 1, "{verification}");
    let receipt_path = root.join(".ai/evidence/WI-PROFILE-SCAN.verification.json");
    assert!(receipt_path.is_file(), "{verification}");
    let preserved = [
        root.join(".ai/project.json"),
        root.join(contract),
        root.join(".ai/work-items/active/WI-PROFILE-SCAN.summary.json"),
        receipt_path,
    ];
    let before: Vec<_> = preserved
        .iter()
        .map(|path| fs::read(path).unwrap())
        .collect();
    fs::write(generated.join("more-auth.py"), "more unrelated noise").unwrap();
    run(&["observe"]);
    run(&["profile", "propose"]);
    mcp_observe();
    assert_eq!(run(&["attach"])["state"], "calibrated");
    for (path, bytes) in preserved.iter().zip(before) {
        assert_eq!(fs::read(path).unwrap(), bytes, "{}", path.display());
    }
    assert!(!root.join(".git/unexpected-profile-filter").exists());
}

#[test]
fn observe_reports_unverified_operation_assurance_without_claiming_a_timestamp() {
    let directory = tempfile::tempdir().unwrap();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(directory.path())
            .status()
            .unwrap()
            .success()
    );
    fs::write(
        directory.path().join("Cargo.toml"),
        "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["observe", "--repo"])
        .arg(directory.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let expected: Vec<_> = ["read_protected", "write", "export", "publish", "delete"]
        .into_iter()
        .map(|operation| {
            serde_json::json!({
                "operation": operation,
                "assurance": "unsupported",
                "evidenceStatus": "unverified",
                "evidenceBasis": null,
                "lastVerifiedAt": null
            })
        })
        .collect();
    assert_eq!(
        value["managedEntries"][0]["mcpTool"],
        "work_item_publish_branch"
    );
    assert_eq!(
        value["managedEntries"][0]["otherRemoteAccess"],
        "not_controlled"
    );
    assert_eq!(
        value["operationAssurance"],
        serde_json::json!({"schemaVersion": 1, "operations": expected})
    );
    assert_eq!(
        value["governanceAssurance"],
        serde_json::json!({
            "assurance": "unsupported",
            "projectRulesCanBeEnabled": false,
            "protectedAction": {"disposition": "denied", "reason": "enforcement_unavailable", "nextAction": "use_enforced_path"}
        })
    );
}
