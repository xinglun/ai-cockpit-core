#![cfg(unix)]

#[path = "support/native_fixture.rs"]
mod native_fixture;

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use serde_json::{Value, json};

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_cockpit-release")
}

fn git(root: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .unwrap()
}

fn source(root: &Path) -> PathBuf {
    let repository = root.join("source");
    fs::create_dir_all(&repository).unwrap();
    fs::write(repository.join("tracked.txt"), "committed source\n").unwrap();
    assert!(git(&repository, &["init", "-q"]).status.success());
    assert!(
        git(&repository, &["config", "user.name", "Fixture"])
            .status
            .success()
    );
    assert!(
        git(
            &repository,
            &["config", "user.email", "fixture@example.invalid"]
        )
        .status
        .success()
    );
    assert!(git(&repository, &["add", "."]).status.success());
    assert!(
        git(&repository, &["commit", "-qm", "source fixture"])
            .status
            .success()
    );
    repository
}

fn write_scanner(path: &Path) {
    let compiled = native_fixture::compile_with_json(
        path.parent().unwrap(),
        path.file_name().unwrap().to_str().unwrap(),
        r##"
        use sha2::{Digest, Sha256};
        use std::{
            env, fs::{self, OpenOptions}, io::{self, Write}, os::unix::ffi::OsStrExt,
            path::Path, process::ExitCode,
        };

        fn main() -> io::Result<ExitCode> {
            let args: Vec<_> = env::args_os().skip(1).collect();
            if matches!(args.as_slice(), [command, help, ..]
                if command == "isolation-manifest" && help == "--help")
            {
                println!("Usage: isolation-manifest --root ROOT --source-checkout-output DIR --check-containment-of FILE --output FILE");
                return Ok(ExitCode::SUCCESS);
            }

            let mut log = OpenOptions::new().create(true).append(true)
                .open(env::var_os("SCANNER_LOG").expect("scanner log path"))?;
            let joined = args.iter().map(|arg| arg.as_bytes()).collect::<Vec<_>>().join(&b' ');
            log.write_all(&joined)?;
            log.write_all(b"\n")?;

            let (mut root, mut output, mut source_output, mut containment) = (None, None, None, None);
            let mut args = args.iter();
            while let Some(arg) = args.next() {
                let slot = match arg.as_bytes() {
                    b"--root" => &mut root,
                    b"--output" => &mut output,
                    b"--source-checkout-output" => &mut source_output,
                    b"--check-containment-of" => &mut containment,
                    _ => continue,
                };
                *slot = Some(args.next().expect("scanner option value"));
            }
            if containment.is_some_and(|file| !file.is_empty()) {
                return Ok(ExitCode::SUCCESS);
            }
            let root = Path::new(root.expect("scanner --root"));
            let output = output.expect("scanner --output");
            if let Some(source_output) = source_output.filter(|path| !path.is_empty()) {
                let code = env::var("SCANNER_SOURCE_EXIT").ok().filter(|value| !value.is_empty())
                    .map_or(0, |value| value.parse::<u8>().expect("synthetic source scanner exit code"));
                if code != 0 {
                    return Ok(ExitCode::from(code));
                }
                let bytes = fs::read(root.join("tracked.txt"))?;
                let digest = Sha256::digest(&bytes);
                fs::create_dir_all(source_output)?;
                writeln!(
                    fs::File::create(output)?,
                    r#"{{"path":"tracked.txt","type":"file","mode":"644","size":"{}","mtime":"1700000000","digest":"sha256:{:x}","target":null,"resolvedTarget":null}}"#,
                    bytes.len(), digest,
                )?;
            } else {
                let name = root.file_name().and_then(|name| name.to_str()).expect("fixture root name");
                writeln!(
                    fs::File::create(output)?,
                    r#"{{"path":{},"type":"directory","mode":"755","size":"0","mtime":"1700000000","digest":null,"target":null,"resolvedTarget":null}}"#,
                    serde_json::to_string(name).expect("encode fixture root name"),
                )?;
            }
            Ok(ExitCode::SUCCESS)
        }
        "##,
    );
    assert_eq!(compiled, path);
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn status(root: &Path) -> String {
    let output = git(root, &["status", "--porcelain=v1"]);
    assert!(output.status.success());
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end_matches('\n')
        .to_owned()
}

fn source_manifest(root: &Path, scanner: &Path, output: &Path, manifest: &Path, log: &Path) {
    assert!(
        Command::new(scanner)
            .args(["isolation-manifest", "--root"])
            .arg(root)
            .arg("--source-checkout-output")
            .arg(output)
            .arg("--output")
            .arg(manifest)
            .env("SCANNER_LOG", log)
            .status()
            .unwrap()
            .success()
    );
}

struct Fixture {
    root: PathBuf,
    source: PathBuf,
    output: PathBuf,
    run_root: PathBuf,
    scanner: PathBuf,
    scanner_log: PathBuf,
    identity: PathBuf,
    source_before_status: String,
}

fn fixture(temp: &Path, source_edit_before_snapshot: bool) -> Fixture {
    let source = source(temp);
    if source_edit_before_snapshot {
        fs::write(source.join("tracked.txt"), "first ordinary edit\n").unwrap();
    }
    let output = temp.join("output");
    let run_root = temp.join("run");
    fs::create_dir_all(&output).unwrap();
    fs::create_dir_all(&run_root).unwrap();
    let scanner = temp.join("scanner");
    let scanner_log = temp.join("scanner.log");
    write_scanner(&scanner);
    let source_before_status = status(&source);
    source_manifest(
        &source,
        &scanner,
        &output,
        &run_root.join("source-before.manifest"),
        &scanner_log,
    );
    fs::write(&scanner_log, "").unwrap();
    for name in ["home", "xdg", "tmp", "cargo"] {
        let root = temp.join(name);
        fs::create_dir_all(&root).unwrap();
        fs::write(
            run_root.join(format!("{name}-before.manifest")),
            format!(
                "{{\"path\":\"{name}\",\"type\":\"directory\",\"mode\":\"755\",\"size\":\"0\",\"mtime\":\"1700000000\",\"digest\":null,\"target\":null,\"resolvedTarget\":null}}\n"
            ),
        )
        .unwrap();
    }
    let identity = output.join("from-agent-doctor.json");
    fs::write(
        &identity,
        json!({"repositoryId":"sha256:adopter"}).to_string(),
    )
    .unwrap();
    Fixture {
        root: temp.to_owned(),
        source,
        output,
        run_root,
        scanner,
        scanner_log,
        identity,
        source_before_status,
    }
}

fn run(fixture: &Fixture, source_exit: Option<u8>) -> Output {
    let mut command = Command::new(binary());
    command
        .arg("adopter-source-integrity")
        .arg("--source-repository")
        .arg(&fixture.source)
        .arg("--source-before-status")
        .arg(&fixture.source_before_status)
        .arg("--source-before-manifest")
        .arg(fixture.run_root.join("source-before.manifest"))
        .arg("--source-output")
        .arg(&fixture.output)
        .args(["--source-repository-id", "sha256:source"])
        .arg("--source-scanner")
        .arg(&fixture.scanner)
        .arg("--run-root")
        .arg(&fixture.run_root)
        .arg("--home-root")
        .arg(fixture.root.join("home"))
        .arg("--xdg-root")
        .arg(fixture.root.join("xdg"))
        .arg("--tmp-root")
        .arg(fixture.root.join("tmp"))
        .arg("--cargo-root")
        .arg(fixture.root.join("cargo"))
        .arg("--manifest-scanner")
        .arg(&fixture.scanner)
        .arg("--containment-scanner")
        .arg(&fixture.scanner)
        .args(["--adopter-repository", "https://example.invalid/adopter"])
        .arg("--repository-identity")
        .arg(&fixture.identity)
        .arg("--output")
        .arg(&fixture.output)
        .env("SCANNER_LOG", &fixture.scanner_log);
    if let Some(code) = source_exit {
        command.env("SCANNER_SOURCE_EXIT", code.to_string());
    }
    command.output().unwrap()
}

#[test]
fn adopter_source_integrity_preserves_success_report_and_check_order() {
    let temp = tempfile::tempdir().unwrap();
    let fixture = fixture(temp.path(), false);
    let output = run(&fixture, None);
    assert!(
        output.status.success(),
        "{output:?}; calls={}",
        fs::read_to_string(&fixture.scanner_log).unwrap()
    );
    let report: Value =
        serde_json::from_slice(&fs::read(fixture.output.join("isolation.json")).unwrap()).unwrap();
    assert_eq!(report["schemaVersion"], 2);
    assert_eq!(report["sourceUnchanged"], true);
    assert_eq!(report["sourceBeforeStatus"], "");
    assert_eq!(report["sourceAfterStatus"], "");
    assert_eq!(report["sourceManifest"]["format"], "typed-jsonl");
    assert_eq!(report["sourceAiDigest"], Value::Null);
    assert_eq!(report["repositoryIsolation"], true);
    assert_eq!(report["releasePublished"], true);
    assert_eq!(report["roots"]["HOME"]["unchanged"], true);
    assert_eq!(report["roots"]["XDG_CONFIG_HOME"]["unchanged"], true);
    assert_eq!(report["roots"]["TMPDIR"]["symlinkTargetsContained"], true);
    assert_eq!(
        report["roots"]["CARGO_HOME"]["symlinkTargetsContained"],
        true
    );
    for name in [
        "source-before",
        "source-after",
        "home-before",
        "home-after",
        "xdg-before",
        "xdg-after",
        "tmp-before",
        "tmp-after",
        "cargo-before",
        "cargo-after",
    ] {
        assert!(
            fixture
                .output
                .join(format!("isolation-manifests/{name}.manifest"))
                .is_file()
        );
    }
    let calls = fs::read_to_string(&fixture.scanner_log).unwrap();
    let calls = calls.lines().collect::<Vec<_>>();
    assert_eq!(calls.len(), 9);
    assert!(calls[0].contains("--source-checkout-output"));
    for (call, name) in calls[1..5].iter().zip(["home", "xdg", "tmp", "cargo"]) {
        assert!(call.contains("--output"), "{call}");
        assert!(call.contains(&format!("{name}-after.manifest")), "{call}");
    }
    for (call, expected) in calls[5..].iter().zip([
        "tmp-before.manifest",
        "tmp-after.manifest",
        "cargo-before.manifest",
        "cargo-after.manifest",
    ]) {
        assert!(call.contains("--check-containment-of"), "{call}");
        assert!(call.contains(expected), "{call}");
    }
}

#[test]
fn adopter_source_integrity_distinguishes_status_and_manifest_changes() {
    let temp = tempfile::tempdir().unwrap();
    let changed_status = fixture(&temp.path().join("status-change"), false);
    fs::write(
        changed_status.source.join("tracked.txt"),
        "changed after snapshot\n",
    )
    .unwrap();
    let output = run(&changed_status, None);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("acceptance modified source checkout")
    );
    assert!(
        !String::from_utf8_lossy(&output.stderr)
            .contains("acceptance modified tracked source or source .ai contents")
    );

    let same_status = fixture(&temp.path().join("manifest-change"), true);
    assert_eq!(same_status.source_before_status, " M tracked.txt");
    fs::write(
        same_status.source.join("tracked.txt"),
        "second ordinary edit\n",
    )
    .unwrap();
    assert_eq!(
        status(&same_status.source),
        same_status.source_before_status
    );
    let output = run(&same_status, None);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("acceptance modified tracked source or source .ai contents"));
    assert!(!stderr.contains("acceptance modified source checkout"));
}

#[test]
fn adopter_source_integrity_propagates_source_snapshot_failure() {
    let temp = tempfile::tempdir().unwrap();
    let fixture = fixture(temp.path(), false);
    let output = run(&fixture, Some(17));
    assert_eq!(output.status.code(), Some(17), "{output:?}");
    let calls = fs::read_to_string(&fixture.scanner_log).unwrap();
    assert_eq!(calls.lines().count(), 1);
    assert!(calls.contains("--source-checkout-output"));
    assert!(!calls.contains("--check-containment-of"));
    assert!(!fixture.output.join("isolation.json").exists());
}
