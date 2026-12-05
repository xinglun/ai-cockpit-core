use std::fs;
use std::process::Command;
use tempfile::tempdir;

#[test]
fn packaged_cli_emits_isolation_manifest_without_runtime_bootstrap() {
    let root = tempdir().expect("temporary root");
    fs::create_dir(root.path().join("nested")).expect("nested");
    fs::write(root.path().join("nested/data.txt"), b"payload").expect("data");
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args([
            "isolation-manifest",
            "--root",
            root.path().to_str().expect("UTF-8 root"),
        ])
        .output()
        .expect("run packaged scanner");
    assert!(output.status.success(), "scanner failed: {:?}", output);
    let text = String::from_utf8(output.stdout).expect("UTF-8 JSONL");
    let records = text
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("JSONL record"))
        .collect::<Vec<_>>();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["path"], "nested");
    assert_eq!(records[1]["path"], "nested/data.txt");
    assert_eq!(records[1]["type"], "file");
    assert_eq!(
        records[1]["digest"],
        "sha256:239f59ed55e737c77147cf55ad0c1b030b6d7ee748a7426952f9b852d5a935e5"
    );
}

#[test]
fn packaged_cli_scans_nul_delimited_selected_paths_once() {
    let root = tempdir().expect("temporary root");
    fs::create_dir(root.path().join(".ai")).expect(".ai");
    fs::write(root.path().join(".ai/project.json"), b"{}").expect("project");
    let path_list = root.path().join("paths");
    fs::write(
        &path_list,
        b"missing.txt\0.ai/project.json\0.ai/project.json\0",
    )
    .expect("path list");
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args([
            "isolation-manifest",
            "--root",
            root.path().to_str().expect("UTF-8 root"),
            "--paths-file",
            path_list.to_str().expect("UTF-8 path list"),
        ])
        .output()
        .expect("run selected scanner");
    assert!(output.status.success(), "scanner failed: {:?}", output);
    let records = String::from_utf8(output.stdout)
        .expect("UTF-8 JSONL")
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("JSONL record"))
        .collect::<Vec<_>>();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["path"], ".ai/project.json");
    assert_eq!(records[1]["path"], "missing.txt");
    assert_eq!(records[1]["type"], "missing");
    assert_eq!(records[1]["mode"], "0");
    assert_eq!(records[1]["size"], "0");
    assert_eq!(records[1]["mtime"], "0");
    assert!(records[1]["digest"].is_null());
    assert!(records[1]["target"].is_null());
    assert!(records[1]["resolvedTarget"].is_null());
}

#[cfg(unix)]
#[test]
fn source_checkout_manifest_preserves_regular_metadata_and_jsonl_order() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, UNIX_EPOCH};

    let root = tempdir().unwrap();
    let git = |arguments: &[&str]| {
        let output = Command::new("git")
            .current_dir(root.path())
            .args(arguments)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    git(&["init", "-q"]);
    let file = root.path().join("tracked.txt");
    fs::write(&file, b"payload").unwrap();
    git(&["add", "tracked.txt"]);
    let directory = root.path().join(".ai/ordinary");
    fs::create_dir_all(&directory).unwrap();
    for (path, mode) in [(&file, 0o640), (&directory, 0o750)] {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        fs::File::open(path)
            .unwrap()
            .set_times(
                fs::FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_123)),
            )
            .unwrap();
    }
    let output_directory = tempdir().unwrap();
    let scan = || {
        let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .arg("isolation-manifest")
            .arg("--root")
            .arg(root.path())
            .arg("--source-checkout-output")
            .arg(output_directory.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let first = scan();
    assert_eq!(first, scan());
    let lines = first.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 3);
    let parent: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(parent["path"], ".ai");
    assert_eq!(
        lines[1],
        format!(
            r#"{{"path":".ai/ordinary","type":"directory","mode":"750","size":"{}","mtime":"1700000123","digest":null,"target":null,"resolvedTarget":null}}"#,
            fs::metadata(directory).unwrap().len()
        )
    );
    assert_eq!(
        lines[2],
        r#"{"path":"tracked.txt","type":"file","mode":"640","size":"7","mtime":"1700000123","digest":"sha256:239f59ed55e737c77147cf55ad0c1b030b6d7ee748a7426952f9b852d5a935e5","target":null,"resolvedTarget":null}"#
    );
}

#[cfg(unix)]
#[test]
fn packaged_source_snapshot_preserves_file_modes_links_and_output_exclusion() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::time::{Duration, UNIX_EPOCH};

    let scratch = tempdir().expect("source fixture");
    let root = scratch.path().canonicalize().expect("canonical fixture");
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    git(&["init", "-q"]);
    fs::create_dir(root.join("nested")).unwrap();
    let file = root.join("nested/tool.txt");
    fs::write(&file, b"payload").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o750)).unwrap();
    fs::File::open(&file)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(UNIX_EPOCH - Duration::from_millis(500)))
        .unwrap();
    symlink("nested/tool.txt", root.join("tool-link")).unwrap();
    git(&["add", "nested/tool.txt", "tool-link"]);

    let state = root.join(".ai/nested");
    fs::create_dir_all(&state).unwrap();
    fs::write(state.join("state.txt"), b"state").unwrap();
    let output_directory = state.join("declared-output");
    let scan = || {
        let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["isolation-manifest", "--root"])
            .arg(&root)
            .arg("--source-checkout-output")
            .arg(&output_directory)
            .output()
            .expect("run packaged source scanner");
        assert!(output.status.success(), "{output:?}");
        output.stdout
    };
    let before = scan();
    fs::create_dir(&output_directory).unwrap();
    fs::write(
        output_directory.join("report.txt"),
        b"ordinary generated output",
    )
    .unwrap();
    assert_eq!(
        before,
        scan(),
        "creating declared output must preserve the source snapshot"
    );

    let text = String::from_utf8(before).expect("UTF-8 JSON lines");
    let records: Vec<serde_json::Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).expect("manifest record"))
        .collect();
    let paths: Vec<_> = records
        .iter()
        .map(|record| record["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        [
            ".ai",
            ".ai/nested",
            ".ai/nested/state.txt",
            "nested/tool.txt",
            "tool-link"
        ]
    );
    let mode = &records[3];
    assert_eq!(mode["type"], "file");
    assert_eq!(mode["mode"], "750");
    assert_eq!(mode["mtime"], "-1");
    assert_eq!(
        mode["digest"],
        "sha256:239f59ed55e737c77147cf55ad0c1b030b6d7ee748a7426952f9b852d5a935e5"
    );
    let link = &records[4];
    assert_eq!(link["type"], "symlink");
    assert_eq!(link["target"], "nested/tool.txt");
    assert_eq!(link["resolvedTarget"], file.to_str().unwrap());
    assert!(link["digest"].is_null());
}
