#[path = "support/isolated_executable_copy.rs"]
mod isolated_executable_copy;

#[path = "../../cockpit-repository/tests/common/synthetic_terminal_supersession.rs"]
mod synthetic_terminal_supersession;

#[path = "../../cockpit-repository/tests/common/promotion_files.rs"]
mod promotion_files;

use serde_json::Value;
use std::{fs, path::Path, process::Command};

#[path = "../../cockpit-repository/tests/common/synthetic_documentation_drift.rs"]
mod synthetic_documentation_drift;

fn copy_clean_source_tree(source: &Path, destination: &Path, relative: &Path) {
    fs::create_dir_all(destination).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if relative.as_os_str().is_empty() && name == ".ai" {
            fs::create_dir(destination.join(".ai")).unwrap();
            fs::copy(
                source.join(".ai/README.md"),
                destination.join(".ai/README.md"),
            )
            .unwrap();
            continue;
        }
        if name == ".git"
            || name == "target"
            || name == ".superpowers"
            || name == ".worktrees"
            || name == "dist"
            || (relative == Path::new("docs") && name == "superpowers")
        {
            continue;
        }
        let relative_path = relative.join(name.as_ref());
        let destination_path = destination.join(name.as_ref());
        let file_type = entry.file_type().unwrap();
        if file_type.is_dir() {
            copy_clean_source_tree(&entry.path(), &destination_path, &relative_path);
        } else if file_type.is_file() {
            fs::copy(entry.path(), destination_path).unwrap();
        } else {
            panic!(
                "unexpected non-regular source fixture path: {}",
                entry.path().display()
            );
        }
    }
}

#[test]
fn supported_legacy_terminal_status_reports_through_native_cli_without_writes() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    synthetic_terminal_supersession::populate(root);
    let before = promotion_files::regular_file_bytes(root);
    let status = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__documentation-status", "--repo"])
        .arg(root)
        .arg("--require-records")
        .output()
        .unwrap();
    assert_eq!(status.status.code(), Some(0), "{status:?}");
    assert_eq!(status.stdout, b"work item status consistency passed\n");
    assert!(status.stderr.is_empty(), "{status:?}");
    assert_eq!(promotion_files::regular_file_bytes(root), before);
}

#[test]
fn documentation_acceptance_rejects_three_language_status_drift() {
    let repo = synthetic_documentation_drift::fixture();
    let root = repo.path();
    let before = promotion_files::regular_file_bytes(root);
    let no_tools = tempfile::tempdir().unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__documentation-status", "--repo"])
        .arg(root)
        .arg("--require-records")
        .env("PATH", no_tools.path())
        .output()
        .unwrap();
    assert_eq!(status.status.code(), Some(1), "{status:?}");
    assert!(status.stdout.is_empty());
    assert_eq!(
        status.stderr,
        b"docs/work-items/WI-990101-synthetic-status.md: three-language status mismatch\n"
    );
    assert_eq!(promotion_files::regular_file_bytes(root), before);

    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .arg("__documentation-acceptance")
        .env("AI_COCKPIT_STATUS_DOCS_REPO", root)
        .env_remove("AI_COCKPIT_GATE_STAGE")
        .env_remove("AI_COCKPIT_COLD_ONBOARDING_DIRECTORY")
        .env_remove("AI_COCKPIT_COLD_ONBOARDING_REPO")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .current_dir(source)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("three-language status mismatch"),
        "{output:?}"
    );
    assert_eq!(promotion_files::regular_file_bytes(root), before);
}

#[test]
fn native_status_cli_reports_current_contract_projection_without_writes() {
    use cockpit_repository::{attach, start_work_item};

    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    for args in [
        &["init", "-q"][..],
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "Current status baseline",
        ][..],
    ] {
        let output = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    attach(root).expect("attach the isolated repository");
    let work_item = "WI-900002-status-cli-current-contract";
    start_work_item(
        root,
        work_item,
        "check current status projection",
        "report ordinary three-language status without writes",
        &["docs/work-items/**".into()],
    )
    .expect("create a current ordinary Contract");
    let contract_path = root.join(format!(".ai/work-items/active/{work_item}.contract.json"));
    let contract: Value = serde_json::from_slice(&fs::read(contract_path).unwrap()).unwrap();
    assert_eq!(contract["protocolVersion"], 1);
    assert_eq!(contract["workItemId"], work_item);
    let work_item_docs = root.join("docs/work-items");
    fs::create_dir_all(&work_item_docs).unwrap();
    let frontmatter =
        format!("---\nworkItemId: {work_item}\nstatus: in_progress\n---\n\nOrdinary fixture.\n");
    for suffix in ["", ".zh-CN", ".ja"] {
        fs::write(
            work_item_docs.join(format!("{work_item}{suffix}.md")),
            &frontmatter,
        )
        .unwrap();
    }
    let parity = root.join("docs/reference");
    fs::create_dir_all(&parity).unwrap();
    for suffix in ["", ".zh-CN", ".ja"] {
        fs::write(
            parity.join(format!("reference-parity{suffix}.md")),
            "| Work Item | Status |\n| --- | --- |\n",
        )
        .unwrap();
    }
    let before = promotion_files::regular_file_bytes(root);
    let no_tools = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__documentation-status", "--repo"])
        .arg(root)
        .arg("--require-records")
        .env("PATH", no_tools.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"work item status consistency passed\n");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(promotion_files::regular_file_bytes(root), before);

    fs::write(
        work_item_docs.join(format!("{work_item}.ja.md")),
        frontmatter.replace("status: in_progress", "status: implemented"),
    )
    .unwrap();
    let before = promotion_files::regular_file_bytes(root);
    let rejected = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__documentation-status", "--repo"])
        .arg(root)
        .arg("--require-records")
        .env("PATH", no_tools.path())
        .output()
        .unwrap();
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(rejected.stdout.is_empty(), "{rejected:?}");
    assert_eq!(
        rejected.stderr,
        format!("docs/work-items/{work_item}.md: three-language status mismatch\n").as_bytes()
    );
    assert_eq!(promotion_files::regular_file_bytes(root), before);
}

#[test]
fn native_status_cli_accepts_metadata_only_nonterminal_projection_without_writes() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    fs::create_dir_all(root.join(".ai")).unwrap();
    fs::write(
        root.join(".ai/project.json"),
        r#"{"repositoryId":"sha256:eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee"}"#,
    )
    .unwrap();
    let work_item = "WI-1000-ordinary-docs";
    let work_item_docs = root.join("docs/work-items");
    fs::create_dir_all(&work_item_docs).unwrap();
    let frontmatter =
        format!("---\nworkItemId: {work_item}\nstatus: in_progress\n---\n\nOrdinary fixture.\n");
    for suffix in ["", ".zh-CN", ".ja"] {
        fs::write(
            work_item_docs.join(format!("{work_item}{suffix}.md")),
            &frontmatter,
        )
        .unwrap();
    }
    let parity = root.join("docs/reference");
    fs::create_dir_all(&parity).unwrap();
    for suffix in ["", ".zh-CN", ".ja"] {
        fs::write(
            parity.join(format!("reference-parity{suffix}.md")),
            "| Work Item | Status |\n| --- | --- |\n",
        )
        .unwrap();
    }
    let before = promotion_files::regular_file_bytes(root);
    let no_tools = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__documentation-status", "--repo"])
        .arg(root)
        .arg("--require-records")
        .env("PATH", no_tools.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"work item status consistency passed\n");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(promotion_files::regular_file_bytes(root), before);
}

#[test]
fn required_documentation_status_rejects_clean_source_and_scans_attached_source() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let runtime = std::env::var_os("AI_COCKPIT_LOCAL_DOCUMENTATION_BIN")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_ai-cockpit").into());
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().join("source");
    copy_clean_source_tree(&source, &root, Path::new(""));
    let scan = || {
        Command::new(&runtime)
            .args(["__documentation-status", "--repo"])
            .arg(&root)
            .arg("--require-records")
            .output()
            .expect("invoke required documentation status entry")
    };
    let clean = scan();
    assert_eq!(clean.status.code(), Some(1), "{clean:?}");
    assert!(
        String::from_utf8_lossy(&clean.stderr).contains(".ai/project.json"),
        "{clean:?}"
    );

    let init = Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(init.status.success(), "{init:?}");
    cockpit_repository::attach(&root).expect("attach isolated source");
    let attached = scan();
    assert!(attached.status.success(), "{attached:?}");
    assert_eq!(attached.stdout, b"work item status consistency passed\n");
}

#[test]
fn grouped_documentation_runtime_runs_complete_source_checks() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__documentation-acceptance-runtime", "--repo"])
        .arg(&source)
        .env("AI_COCKPIT_GATE_STAGE", "pull_request")
        .env_remove("AI_COCKPIT_STATUS_DOCS_REPO")
        .env_remove("AI_COCKPIT_COLD_ONBOARDING_DIRECTORY")
        .env_remove("AI_COCKPIT_COLD_ONBOARDING_REPO")
        .current_dir(&source)
        .output()
        .expect("run the source-built grouped documentation Runtime");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("\"baselineBytes\""), "{output:?}");
    assert!(
        stdout.contains("terminal documentation status consistency is deferred"),
        "{output:?}"
    );
}

#[test]
fn current_preloaded_binary_accepts_documentation_through_grouped_runtime() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let output = Command::new(binary)
        .arg("__documentation-acceptance")
        .env("AI_COCKPIT_GATE_STAGE", "pull_request")
        .env("AI_COCKPIT_LOCAL_DOCUMENTATION_BIN", binary)
        .env("CARGO_NET_OFFLINE", "true")
        .env_remove("AI_COCKPIT_STATUS_DOCS_REPO")
        .env_remove("AI_COCKPIT_COLD_ONBOARDING_DIRECTORY")
        .env_remove("AI_COCKPIT_COLD_ONBOARDING_REPO")
        .current_dir(&source)
        .output()
        .expect("run documentation acceptance with the current preloaded binary");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("terminal documentation status consistency is deferred"),
        "{output:?}"
    );
    assert!(
        stdout.contains("documentation acceptance passed"),
        "{output:?}"
    );
    assert!(!String::from_utf8_lossy(&output.stderr).contains("AC-PERF-001"));
}

#[test]
fn separate_preloaded_runtime_reports_real_documentation_process_budget() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bin = env!("CARGO_BIN_EXE_ai-cockpit");
    let isolated = tempfile::tempdir().expect("alternate Runtime directory");
    let alternate = isolated.path().join(format!(
        "acceptance-runtime{}",
        std::env::consts::EXE_SUFFIX
    ));
    isolated_executable_copy::copy(bin, &alternate, std::time::Duration::from_secs(120))
        .expect("copy the current candidate under a separate path");
    for (language, phrase) in [
        (Some("zh-CN"), "实际值 6，参考值 2"),
        (Some("ja-JP"), "実測値 6、基準値 2"),
        (Some("en-US"), "actual 6, reference 2"),
        (None, "actual 6, reference 2"),
    ] {
        let mut command = Command::new(bin);
        command
            .arg("__documentation-acceptance")
            .current_dir(&source)
            .env("AI_COCKPIT_GATE_STAGE", "pull_request")
            .env("AI_COCKPIT_LOCAL_DOCUMENTATION_BIN", &alternate)
            .env("CARGO_NET_OFFLINE", "true");
        for key in [
            "AI_COCKPIT_LANGUAGE",
            "LC_ALL",
            "LANGUAGE",
            "LANG",
            "AI_COCKPIT_STATUS_DOCS_REPO",
            "AI_COCKPIT_COLD_ONBOARDING_DIRECTORY",
            "AI_COCKPIT_COLD_ONBOARDING_REPO",
        ] {
            command.env_remove(key);
        }
        if let Some(language) = language {
            command.env("AI_COCKPIT_LANGUAGE", language);
        }
        let output = command
            .output()
            .expect("run ordinary separate-binary documentation acceptance");
        assert!(output.status.success(), "{output:?}");
        let diagnostics = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            diagnostics.matches("AC-PERF-001").count(),
            1,
            "{diagnostics}"
        );
        assert!(diagnostics.contains(phrase), "{diagnostics}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("documentation acceptance passed")
        );
    }
}

#[test]
fn documentation_acceptance_stops_at_an_unavailable_preloaded_reader() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let isolated = tempfile::tempdir().expect("unavailable Runtime path");
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .arg("__documentation-acceptance")
        .current_dir(source)
        .env("AI_COCKPIT_GATE_STAGE", "pull_request")
        .env(
            "AI_COCKPIT_LOCAL_DOCUMENTATION_BIN",
            isolated.path().join("not-installed"),
        )
        .env("CARGO_NET_OFFLINE", "true")
        .output()
        .expect("run acceptance with an unavailable reader");
    assert_eq!(output.status.code(), Some(1));
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    assert!(
        diagnostics.contains("check whether terminal documentation records are available"),
        "{diagnostics}"
    );
    assert!(!diagnostics.contains("AC-PERF-001"), "{diagnostics}");
    assert!(!String::from_utf8_lossy(&output.stdout).contains("documentation acceptance passed"));
}

#[test]
fn attached_non_pull_request_requires_promotion_receipt_before_grouped_runtime() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().join("source");
    copy_clean_source_tree(&source, &root, Path::new(""));
    fs::write(
        root.join(".ai/attached-record"),
        "synthetic attached source\n",
    )
    .unwrap();
    let missing_receipt = root.join("missing-promotion-receipt.json");
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let output = Command::new(binary)
        .arg("__documentation-acceptance")
        .arg("--promotion-receipt")
        .arg(&missing_receipt)
        .env("AI_COCKPIT_LOCAL_DOCUMENTATION_BIN", binary)
        .env("AI_COCKPIT_GATE_STAGE", "merge")
        .env("AI_COCKPIT_GATE_ROUTE_RECEIPT_DIGEST", "fixture-digest")
        .env("CARGO_NET_OFFLINE", "true")
        .env_remove("AI_COCKPIT_STATUS_DOCS_REPO")
        .env_remove("AI_COCKPIT_COLD_ONBOARDING_DIRECTORY")
        .env_remove("AI_COCKPIT_COLD_ONBOARDING_REPO")
        .current_dir(&root)
        .output()
        .expect("run attached non-PR acceptance with the missing receipt");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("invalid promotion receipt"),
        "{output:?}"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains("\"baselineBytes\""),
        "grouped runtime must not start before receipt validation: {output:?}"
    );
    assert!(
        !stdout.contains("documentation acceptance passed"),
        "acceptance must not pass without its required receipt: {output:?}"
    );
}

#[test]
fn versioned_archived_record_metadata_is_checked_without_interpreters() {
    use cockpit_repository::{
        archive_work_item, attach, checkpoint_work_item, finish_work_item, preflight_work_item,
        record_verification, start_work_item,
    };

    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    for args in [
        &["init", "-q"][..],
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "Isolated baseline",
        ][..],
    ] {
        let output = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    attach(root).expect("attach isolated repository");
    let id = "WI-900001-doc-metadata";
    start_work_item(
        root,
        id,
        "Metadata fixture",
        "Check current archive metadata",
        &[".ai/**".into()],
    )
    .expect("start fixture through the native API");
    let contract = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    preflight_work_item(root, &contract).expect("preflight the native Contract");
    checkpoint_work_item(root, id).expect("checkpoint the isolated Work Item");
    record_verification(
        root,
        id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.23",
        &cockpit_core::Digest::sha256_bytes(b"isolated regression Runtime"),
    )
    .expect("record fixture verification");
    finish_work_item(root, id).expect("finish isolated Work Item");
    archive_work_item(root, id).expect("archive through the native API");
    let archive = root.join(format!(".ai/work-items/archive/{id}.contract.json"));
    let archived_bytes = fs::read(&archive).unwrap();
    let mut contract: Value = serde_json::from_slice(&archived_bytes).unwrap();
    assert!(!contract["protocolVersion"].is_null());

    let docs = root.join("docs/work-items");
    let parity = root.join("docs/reference");
    fs::create_dir_all(&docs).unwrap();
    fs::create_dir_all(&parity).unwrap();
    let metadata = format!(
        "---\r\nworkItemId: {id}\r\nstatus: in_progress\r\nlastVerifiedBy: {id}\r\n---\r\n"
    );
    for suffix in ["", ".zh-CN", ".ja"] {
        fs::write(docs.join(format!("{id}{suffix}.md")), &metadata).unwrap();
        fs::write(
            parity.join(format!("reference-parity{suffix}.md")),
            "# Parity\n",
        )
        .unwrap();
    }
    let empty_path = tempfile::tempdir().unwrap();
    let scan = || {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__documentation-status", "--repo"])
            .arg(root)
            .arg("--require-records")
            .env("PATH", empty_path.path())
            .output()
            .unwrap()
    };
    let pass = scan();
    assert_eq!(pass.status.code(), Some(0), "{pass:?}");
    assert_eq!(pass.stdout, b"work item status consistency passed\n");

    let localized = docs.join(format!("{id}.ja.md"));
    fs::write(&localized, metadata.replace("in_progress", "implemented")).unwrap();
    let rejected = scan();
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("three-language status mismatch"));
    assert_eq!(fs::read(&archive).unwrap(), archived_bytes);

    fs::write(&localized, &metadata).unwrap();
    contract.as_object_mut().unwrap().remove("protocolVersion");
    fs::write(&archive, serde_json::to_vec(&contract).unwrap()).unwrap();
    let rejected = scan();
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("missing field `protocolVersion`"));
}
