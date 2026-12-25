#![cfg(unix)]

#[path = "support/native_fixture.rs"]
mod native_fixture;

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};

use cockpit_release::handoff::{Destination, HandoffDocument, Issuer, ReleaseBinding};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const TARGET: &str = "x86_64-unknown-linux-gnu";

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_cockpit-release")
}

fn git(root: &Path, arguments: &[&str]) -> Output {
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(arguments)
        .output()
        .unwrap()
}

fn source_checkout(root: &Path) -> String {
    fs::create_dir_all(root.join(".ai")).unwrap();
    fs::write(root.join("Cargo.lock"), b"fixture lock\n").unwrap();
    fs::write(root.join("source.txt"), b"source input\n").unwrap();
    fs::write(root.join(".ai/project.json"), b"{\"name\":\"fixture\"}\n").unwrap();
    assert!(git(root, &["init", "-q"]).status.success());
    assert!(
        git(root, &["config", "user.name", "Fixture"])
            .status
            .success()
    );
    assert!(
        git(root, &["config", "user.email", "fixture@example.invalid"])
            .status
            .success()
    );
    assert!(git(root, &["add", "."]).status.success());
    assert!(
        git(root, &["commit", "-qm", "fixture source"])
            .status
            .success()
    );
    String::from_utf8(git(root, &["rev-parse", "HEAD^{commit}"]).stdout)
        .unwrap()
        .trim()
        .to_owned()
}

fn release_manifest(commit: &str, version: &str, tag: &str, digest: &str) -> Value {
    json!({
        "commit": commit,
        "artifacts": [{
            "target": TARGET,
            "archive": {"sha256": digest}
        }],
        "version": version,
        "tag": tag
    })
}

fn write_scanner(path: &Path) {
    let compiled = native_fixture::compile(
        path.parent().unwrap(),
        path.file_name().unwrap().to_str().unwrap(),
        r##"
        use std::{
            env, fs::{self, OpenOptions}, io::{self, Write}, os::unix::ffi::OsStrExt,
            process::ExitCode,
        };

        fn main() -> io::Result<ExitCode> {
            let args: Vec<_> = env::args_os().skip(1).collect();
            if matches!(args.as_slice(), [command, help, ..]
                if command == "isolation-manifest" && help == "--help")
            {
                println!("Usage: isolation-manifest --root ROOT --source-checkout-output DIR --output FILE");
                return Ok(ExitCode::SUCCESS);
            }

            let mut log = OpenOptions::new().create(true).append(true)
                .open(env::var_os("SCANNER_LOG").expect("scanner log path"))?;
            let joined = args.iter().map(|arg| arg.as_bytes()).collect::<Vec<_>>().join(&b' ');
            log.write_all(&joined)?;
            log.write_all(b"\n")?;
            let code = env::var("SCANNER_EXIT_CODE").ok().filter(|value| !value.is_empty())
                .map_or(0, |value| value.parse::<u8>().expect("synthetic scanner exit code"));
            if code != 0 {
                return Ok(ExitCode::from(code));
            }

            let mut output = None;
            let mut args = args.iter();
            while let Some(arg) = args.next() {
                if arg == "--output" {
                    output = Some(args.next().expect("scanner output path"));
                }
            }
            let record = br#"{"path":"source.txt","type":"file","mode":"644","size":"13","mtime":"1700000000","digest":"sha256:fixture","target":null,"resolvedTarget":null}"#;
            let mut output = fs::File::create(output.expect("scanner --output"))?;
            output.write_all(record)?;
            output.write_all(b"\n")?;
            Ok(ExitCode::SUCCESS)
        }
        "##,
    );
    assert_eq!(compiled, path);
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

struct StagePaths {
    source: std::path::PathBuf,
    output: std::path::PathBuf,
    run_root: std::path::PathBuf,
    scanner: std::path::PathBuf,
    scanner_log: std::path::PathBuf,
    from_manifest: std::path::PathBuf,
    target_manifest: std::path::PathBuf,
    phase_identity: std::path::PathBuf,
    receipts: std::path::PathBuf,
    plan: std::path::PathBuf,
    steps: std::path::PathBuf,
}

fn prepare(root: &Path, commit: &str) -> StagePaths {
    let source = root.join("source");
    let output = root.join("output");
    let run_root = root.join("run");
    fs::create_dir_all(&output).unwrap();
    fs::create_dir_all(&run_root).unwrap();
    let from_manifest = output.join("from-release-manifest.json");
    let target_manifest = output.join("to-release-manifest.json");
    fs::write(
        &from_manifest,
        serde_json::to_vec(&release_manifest(
            commit,
            "1.2.0",
            "v1.2.0",
            &"a".repeat(64),
        ))
        .unwrap(),
    )
    .unwrap();
    fs::write(
        &target_manifest,
        serde_json::to_vec(&release_manifest(
            commit,
            "1.3.0",
            "v1.3.0",
            &"b".repeat(64),
        ))
        .unwrap(),
    )
    .unwrap();
    let scanner = root.join("scanner");
    let scanner_log = root.join("scanner.log");
    write_scanner(&scanner);
    StagePaths {
        source,
        output: output.clone(),
        run_root,
        scanner,
        scanner_log,
        from_manifest,
        target_manifest,
        phase_identity: output.join("phase-identity.json"),
        receipts: output.join("phase-receipts.json"),
        plan: root.join("phase-plan.json"),
        steps: root.join("steps.jsonl"),
    }
}

fn run_stage(paths: &StagePaths, scanner_exit_code: u8) -> Output {
    let source_manifest = paths.run_root.join("source-before.manifest");
    let source_verification = paths.output.join("source-verification.json");
    Command::new(binary())
        .args(["adopter-phase-progress", "source-verification"])
        .arg("--source-repository")
        .arg(&paths.source)
        .args(["--source-repository-id", "sha256:source-id"])
        .arg("--target-manifest")
        .arg(&paths.target_manifest)
        .arg("--scanner")
        .arg(&paths.scanner)
        .arg("--source-manifest")
        .arg(&source_manifest)
        .arg("--source-verification-output")
        .arg(&source_verification)
        .args(["--from-tag", "v1.2.0", "--from-version", "1.2.0"])
        .arg("--from-manifest")
        .arg(&paths.from_manifest)
        .args(["--to-tag", "v1.3.0", "--to-version", "1.3.0"])
        .args(["--target", TARGET, "--archive-extension", "tar.gz"])
        .args(["--runtime-digest", &format!("sha256:{}", "c".repeat(64))])
        .args(["--formula-digest", "", "--handoff-digest", ""])
        .arg("--output-dir")
        .arg(&paths.output)
        .arg("--phase-identity")
        .arg(&paths.phase_identity)
        .args(["--scope", "candidate"])
        .arg("--receipts")
        .arg(&paths.receipts)
        .arg("--plan")
        .arg(&paths.plan)
        .arg("--prepare-evidence")
        .arg(&paths.target_manifest)
        .arg("--runtime-evidence")
        .arg(paths.output.join("to-runtime.json"))
        .arg("--steps-jsonl")
        .arg(&paths.steps)
        .arg("--attempt")
        .arg("1")
        .env("SCANNER_LOG", &paths.scanner_log)
        .env("SCANNER_EXIT_CODE", scanner_exit_code.to_string())
        .output()
        .unwrap()
}

fn sha256(path: &Path) -> String {
    format!(
        "sha256:{}",
        hex::encode(Sha256::digest(fs::read(path).unwrap()))
    )
}

#[test]
fn n_minus_one_source_verification_stage_records_read_only_snapshot_and_success_receipts() {
    let root = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let source = root.path().join("source");
    fs::create_dir_all(&source).unwrap();
    let commit = source_checkout(&source);
    fs::write(source.join("source.txt"), b"ordinary local change\n").unwrap();
    fs::create_dir_all(source.join(".ai")).unwrap();
    fs::write(source.join(".ai/project.json"), b"{\"name\":\"fixture\"}\n").unwrap();
    let paths = prepare(root.path(), &commit);

    let output = run_stage(&paths, 0);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    let source_status = String::from_utf8(git(&paths.source, &["status", "--porcelain=v1"]).stdout)
        .unwrap()
        .trim_end_matches('\n')
        .to_owned();
    let source_manifest = paths.run_root.join("source-before.manifest");
    let report: Value =
        serde_json::from_slice(&fs::read(paths.output.join("source-verification.json")).unwrap())
            .unwrap();
    let identity: Value =
        serde_json::from_slice(&fs::read(&paths.phase_identity).unwrap()).unwrap();
    let receipts: Value = serde_json::from_slice(&fs::read(&paths.receipts).unwrap()).unwrap();
    let steps = fs::read_to_string(&paths.steps).unwrap();

    assert_eq!(result["sourceCommit"], commit);
    assert_eq!(result["sourceStatus"], source_status);
    assert_eq!(
        result["sourceAiDigest"],
        sha256(&paths.source.join(".ai/project.json"))
    );
    assert_eq!(report["schemaVersion"], 1);
    assert_eq!(report["phase"], "source_verification_build");
    assert_eq!(
        report["source"]["repository"],
        paths.source.display().to_string()
    );
    assert_eq!(report["source"]["repositoryId"], "sha256:source-id");
    assert_eq!(report["source"]["commit"], commit);
    assert_eq!(report["source"]["status"], source_status);
    assert_eq!(report["source"]["manifestDigest"], sha256(&source_manifest));
    assert_eq!(report["runtime"]["version"], "1.3.0");
    assert_eq!(identity["source"]["commit"], commit);
    assert_eq!(receipts["results"][0]["phase"], "prepare");
    assert_eq!(receipts["results"][0]["status"], "succeeded");
    assert_eq!(receipts["results"][1]["phase"], "source_verification_build");
    assert_eq!(receipts["results"][1]["status"], "succeeded");
    assert_eq!(
        steps,
        "{\"name\":\"public-release-pins\",\"state\":\"passed\"}\n"
    );
    assert_eq!(
        String::from_utf8(git(&paths.source, &["status", "--porcelain=v1"]).stdout)
            .unwrap()
            .trim_end_matches('\n'),
        source_status
    );
    assert_eq!(
        fs::read(paths.source.join("source.txt")).unwrap(),
        b"ordinary local change\n"
    );
    let scanner_call = fs::read_to_string(&paths.scanner_log).unwrap();
    assert!(scanner_call.contains("isolation-manifest --root"));
    assert!(scanner_call.contains(paths.source.to_str().unwrap()));
    assert!(scanner_call.contains(paths.output.to_str().unwrap()));
    assert!(scanner_call.contains(source_manifest.to_str().unwrap()));

    let report_path = paths.output.join("source-verification.json");
    let historical = format!("{}\n\n", serde_json::to_string(&report).unwrap());
    fs::write(&report_path, &historical).unwrap();
    let mut historical_receipts = receipts;
    historical_receipts["results"][1]["evidence"]["digest"] = json!(sha256(&report_path));
    let historical_receipts = serde_json::to_vec(&historical_receipts).unwrap();
    fs::write(&paths.receipts, &historical_receipts).unwrap();
    let resumed = run_stage(&paths, 0);
    assert!(resumed.status.success(), "{resumed:?}");
    assert_eq!(fs::read(&report_path).unwrap(), historical.as_bytes());
    assert_eq!(fs::read(&paths.receipts).unwrap(), historical_receipts);

    let entry = include_str!("../src/bin/cockpit-release/adopter_upgrade_entry.rs");
    let assets = include_str!("../src/bin/cockpit-release/adopter_upgrade_entry/assets.rs");
    let prepare = entry.find("assets::prepare(self, &root, state)?").unwrap();
    let verify = entry.find("phase::source_verification_with(").unwrap();
    assert!(prepare < verify);
    assert!(assets.contains("upgrade_publish_handoff::prepare("));
    assert!(entry.contains(r#"install::fail_if_injected("BEFORE", "before", phase, 96)"#));
    assert!(entry.contains(r#"install::fail_if_injected("AFTER", "after", phase, 97)"#));
    let source_stage = &entry[verify..];
    assert!(source_stage.contains("formula_digest: handoffs.formula"));
    assert!(source_stage.contains("handoff_digest: handoffs.digest"));
}

#[test]
fn n_minus_one_resume_binds_cached_formula_before_recording_the_handoff() {
    let root = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let source = root.path().join("source");
    let commit = source_checkout(&source);
    let paths = prepare(root.path(), &commit);
    let metadata = root.path().join("release.json");
    let handoff = root.path().join("handoff.json");
    let formula = b"synthetic release formula\n";
    let cache = paths.output.join(".resume-cache");
    fs::create_dir(&cache).unwrap();
    let cached = cache.join("to-ai-cockpit.rb");
    fs::write(&cached, formula).unwrap();
    let formula_digest = format!("{:x}", Sha256::digest(formula));
    let manifest_digest = sha256(&paths.target_manifest);
    let mut release = json!({
        "id": 123, "tag_name": "v1.3.0", "draft": false, "prerelease": false,
        "assets": [{
            "name": "ai-cockpit.rb",
            "browser_download_url": "https://github.com/fixture/adopter/releases/download/v1.3.0/ai-cockpit.rb"
        }]
    });
    fs::write(&metadata, serde_json::to_vec(&release).unwrap()).unwrap();
    let now = chrono::Utc::now();
    let document = HandoffDocument::new(
        Issuer {
            repository: "fixture/adopter".into(),
            workflow_ref: format!("fixture/adopter/.github/workflows/release.yml@{commit}"),
            run_id: 42,
        },
        Destination {
            repository: "fixture/homebrew-tap".into(),
            base_ref: "main".into(),
            path: "Formula/ai-cockpit.rb".into(),
        },
        ReleaseBinding {
            tag: "v1.3.0".into(),
            commit,
            provider_release_id: 123,
            manifest_sha256: manifest_digest.trim_start_matches("sha256:").into(),
            formula_sha256: formula_digest.clone(),
        },
        "open_pull_request".into(),
        now,
        now + chrono::Duration::hours(1),
    )
    .unwrap();
    fs::write(&handoff, document.canonical_bytes().unwrap()).unwrap();

    let curl = native_fixture::compile(
        &paths.run_root,
        "curl",
        r#"
        use std::{env, fs::OpenOptions, io::Write, os::unix::ffi::OsStrExt, process};

        fn main() {
            let url = env::args_os().skip(1).last().expect("fixture curl URL");
            let mut log = OpenOptions::new().append(true).create(true)
                .open(env::var_os("ADOPTER_FIXTURE_CURL_LOG").expect("fixture curl log"))
                .expect("open fixture curl log");
            log.write_all(url.as_bytes()).expect("log fixture curl URL");
            log.write_all(b"\n").expect("finish fixture curl record");
            process::exit(22);
        }
        "#,
    );
    fs::set_permissions(&curl, fs::Permissions::from_mode(0o700)).unwrap();
    let curl_log = paths.run_root.join("curl.log");
    let git = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|directory| directory.join("git"))
        .find(|candidate| candidate.is_file())
        .expect("real Git for isolated fixture PATH");
    std::os::unix::fs::symlink(git, paths.run_root.join("git")).unwrap();
    let run = |resume: bool| {
        let mut command = Command::new(binary());
        command
            .args([
                "adopter-phase-progress",
                "upgrade-publish-handoff",
                "--repository",
                "fixture/adopter",
                "--tag",
                "v1.3.0",
                "--handoff",
            ])
            .arg(&handoff)
            .arg("--source-repository")
            .arg(&source)
            .arg("--target-manifest")
            .arg(&paths.target_manifest)
            .arg("--release-json")
            .arg(&metadata)
            .arg("--output-dir")
            .arg(&paths.output)
            .arg("--steps-jsonl")
            .arg(&paths.steps)
            .env("PATH", &paths.run_root)
            .env("ADOPTER_FIXTURE_CURL_LOG", &curl_log);
        if resume {
            command.arg("--resume");
        }
        command.output().unwrap()
    };
    let result = run(true);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&result.stdout).unwrap(),
        json!({
            "formulaDigest": formula_digest, "handoffDigest": sha256(&handoff)
        })
    );
    let restored = paths.output.join("to-ai-cockpit.rb");
    assert_eq!(fs::read(&restored).unwrap(), formula);
    let steps = fs::read_to_string(&paths.steps).unwrap();
    assert_eq!(
        steps,
        "{\"name\":\"publish-handoff\",\"state\":\"passed\"}\n"
    );

    assert!(
        !curl_log.exists(),
        "resumed handoff must not try a download"
    );

    let fetch_failure = run(false);
    assert_eq!(fetch_failure.status.code(), Some(22), "{fetch_failure:?}");
    assert!(fetch_failure.stdout.is_empty());
    let curl_calls = fs::read(&curl_log).unwrap();
    assert_eq!(
        curl_calls,
        b"https://github.com/fixture/adopter/releases/download/v1.3.0/ai-cockpit.rb\n"
    );
    assert_eq!(fs::read(&restored).unwrap(), formula);
    assert_eq!(fs::read(&cached).unwrap(), formula);
    assert_eq!(fs::read_to_string(&paths.steps).unwrap(), steps);

    fs::write(&cached, b"different formula\n").unwrap();
    let mismatch = run(true);
    assert_eq!(mismatch.status.code(), Some(1), "{mismatch:?}");
    assert!(
        String::from_utf8_lossy(&mismatch.stderr)
            .contains("published handoff does not bind the public target Release assets")
    );
    assert!(mismatch.stdout.is_empty());
    assert_eq!(fs::read_to_string(&paths.steps).unwrap(), steps);

    release["assets"][0]["browser_download_url"] =
        json!("https://github.com/fixture/adopter/releases/download/v1.3.0/wrong.rb");
    fs::write(&metadata, serde_json::to_vec(&release).unwrap()).unwrap();
    let wrong_asset = run(true);
    assert_eq!(wrong_asset.status.code(), Some(1), "{wrong_asset:?}");
    assert!(
        String::from_utf8_lossy(&wrong_asset.stderr)
            .contains("Formula URL is outside the requested public target Release")
    );
    assert_eq!(fs::read_to_string(&paths.steps).unwrap(), steps);
    assert_eq!(fs::read(&curl_log).unwrap(), curl_calls);
}

#[test]
fn n_minus_one_source_verification_rejects_target_commit_mismatch_before_snapshot_or_receipt() {
    let root = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let source = root.path().join("source");
    fs::create_dir_all(&source).unwrap();
    let commit = source_checkout(&source);
    let mismatch = "f".repeat(40);
    assert_ne!(mismatch, commit);
    let paths = prepare(root.path(), &mismatch);

    let output = run_stage(&paths, 0);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("target release manifest commit does not match source checkout HEAD"),
        "{output:?}"
    );
    assert!(!paths.phase_identity.exists());
    assert!(!paths.receipts.exists());
    assert!(!paths.run_root.join("source-before.manifest").exists());
    assert!(!paths.scanner_log.exists());
}

#[test]
fn n_minus_one_source_verification_propagates_ordinary_scanner_exit_code() {
    let root = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let source = root.path().join("source");
    fs::create_dir_all(&source).unwrap();
    let commit = source_checkout(&source);
    let paths = prepare(root.path(), &commit);

    let output = run_stage(&paths, 17);
    assert_eq!(output.status.code(), Some(17), "{output:?}");
    assert!(!paths.phase_identity.exists());
    assert!(!paths.receipts.exists());
    assert!(
        fs::read_to_string(&paths.scanner_log)
            .unwrap()
            .contains("isolation-manifest --root")
    );
}
