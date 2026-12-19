#[path = "repository_prechecks_regression/candidate_evidence_precheck.rs"]
mod candidate_evidence_precheck;

#[cfg(unix)]
#[path = "support/native_fixture.rs"]
mod native_fixture;

#[cfg(unix)]
#[path = "support/cargo_suite_evidence_fixture.rs"]
mod cargo_suite_evidence_fixture;

use std::process::Command;

#[cfg(unix)]
fn python_free_path() -> tempfile::TempDir {
    use std::os::unix::fs::symlink;

    let directory = tempfile::tempdir().expect("isolated tool path");
    let path = std::env::var_os("PATH").expect("PATH");
    for parent in std::env::split_paths(&path) {
        let Ok(entries) = std::fs::read_dir(parent) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let lowered = name.to_string_lossy().to_ascii_lowercase();
            if lowered.starts_with("python") || lowered.starts_with("pypy") {
                continue;
            }
            let destination = directory.path().join(name);
            if destination.exists() || symlink(entry.path(), destination).is_err() {
                continue;
            }
        }
    }
    directory
}

#[cfg(unix)]
fn failing_cargo_path() -> tempfile::TempDir {
    let directory = python_free_path();
    std::fs::remove_file(directory.path().join("cargo")).expect("remove cargo link");
    native_fixture::compile(
        directory.path(),
        "cargo",
        r#"fn main() { eprintln!("synthetic first workflow command failed"); std::process::exit(17); }"#,
    );
    directory
}

#[test]
fn managed_verification_rejects_duplicate_repository_argument() {
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["verify-managed", "--repo", "/tmp/one", "--repo", "/tmp/two"])
        .output()
        .expect("run managed verification parser");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("duplicate managed verification argument: --repo")
    );
}

#[test]
fn managed_verification_rejects_unknown_and_incomplete_arguments() {
    for (arguments, expected) in [
        (
            vec!["--unknown-argument"],
            "unsupported managed verification argument: --unknown-argument",
        ),
        (
            vec!["--command", "anything"],
            "unsupported managed verification argument: --command",
        ),
        (vec!["--repo"], "missing value for --repo"),
        (vec!["--repo", "--plan-only"], "missing value for --repo"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .arg("verify-managed")
            .args(&arguments)
            .output()
            .expect("run managed verification parser");
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains(expected));
    }
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["verify-managed", "--runtime", "/bin/echo"])
        .output()
        .expect("run managed verification required arguments");
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("usage:"));
}

#[test]
fn plan_only_forwards_only_the_verification_request() {
    let directory = tempfile::tempdir().expect("repository fixture");
    let repository = directory
        .path()
        .canonicalize()
        .expect("canonical repository");
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args([
            "verify-managed",
            "--runtime",
            "/bin/echo",
            "--repo",
            repository.to_str().expect("repository path"),
            "--work-item",
            "WI-PRECHECK",
            "--plan-only",
            "--stage",
            "task",
        ])
        .output()
        .expect("run managed plan-only entry");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(output.stdout).expect("echo output"),
        format!(
            "verify --repo {} --work-item WI-PRECHECK --plan-only --stage task\n",
            repository.display()
        )
    );
}

fn git(repository: &std::path::Path, arguments: &[&str]) {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(repository)
        .output()
        .expect("run synthetic Git command");
    assert!(
        output.status.success(),
        "git {arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn repository(path: &std::path::Path) {
    std::fs::create_dir_all(path).expect("create repository");
    git(path, &["init", "-q"]);
    git(path, &["config", "user.name", "Fixture"]);
    git(path, &["config", "user.email", "fixture@example.invalid"]);
    git(
        path,
        &["commit", "-qm", "fixture baseline", "--allow-empty"],
    );
}

#[test]
fn actual_managed_entry_rejects_missing_contract_without_writes() {
    let temporary = tempfile::tempdir().expect("fixture root");
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let repo = temporary.path().join("repository without Work Items");
    repository(&repo);
    let before = std::fs::read_dir(&repo)
        .expect("repository entries")
        .map(|entry| entry.expect("repository entry").file_name())
        .collect::<std::collections::BTreeSet<_>>();
    let output = Command::new(binary)
        .args([
            "verify-managed",
            "--runtime",
            binary,
            "--repo",
            repo.to_str().expect("repository path"),
            "--work-item",
            "WI-SYNTHETIC-NO-AUTH",
            "--workers",
            "1",
        ])
        .current_dir(&repo)
        .output()
        .expect("run actual managed verification entry");
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Work Item Contract/Archive not found")
    );
    assert!(output.stdout.is_empty());
    assert!(!repo.join(".ai").exists());
    let after = std::fs::read_dir(&repo)
        .expect("repository entries after rejection")
        .map(|entry| entry.expect("repository entry").file_name())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(before, after);
}

#[cfg(unix)]
#[test]
fn source_precheck_runs_workflow_convergence_without_python() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
        .expect("workspace root");
    let path = python_free_path();
    let isolated_path = std::env::join_paths([path.path()]).expect("one isolated PATH entry");
    let missing = std::fs::symlink_metadata(path.path().join("python3"))
        .expect_err("no python3 candidate in the isolated PATH");
    assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__source-repository-prechecks", "--repo"])
        .arg(root)
        .env("PATH", &isolated_path)
        .current_dir(root)
        .output()
        .expect("run the native source precheck entry");
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("workflow convergence policy regression passed"));
}

#[cfg(unix)]
#[test]
fn source_precheck_stops_after_the_first_workflow_command_fails() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
        .expect("workspace root");
    let path = failing_cargo_path();
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__source-repository-prechecks", "--repo"])
        .arg(root)
        .env("PATH", path.path())
        .current_dir(root)
        .output()
        .expect("run the source precheck entry with a failing first command");
    assert_eq!(output.status.code(), Some(17), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr)
            .matches("synthetic first workflow command failed")
            .count(),
        1,
        "{output:?}"
    );
    assert!(
        !String::from_utf8_lossy(&output.stdout)
            .contains("workflow convergence policy regression passed")
    );
}

#[cfg(unix)]
#[test]
fn source_precheck_uses_one_git_query_and_preserves_both_root_checks() {
    use std::{fs, os::unix::fs::PermissionsExt, path::Path};

    let fixture = tempfile::tempdir().expect("Git process fixture");
    let repo = fixture.path().join("source with spaces");
    repository(&repo);
    let repo = repo.canonicalize().expect("fixture repository root");
    let nested = repo.join("nested");
    fs::create_dir(&nested).expect("nested repository path");
    let outside = fixture.path().join("not a worktree");
    fs::create_dir_all(outside.join(".github/workflows")).expect("outside source path");
    fs::write(
        outside.join(".github/workflows/ci.yml"),
        "fixture workflow\n",
    )
    .expect("outside canonical precheck");

    let tools = fixture.path().join("path");
    fs::create_dir(&tools).expect("isolated PATH");
    let git_log = fixture.path().join("git-arguments.log");
    let wrapper = tools.join("git");
    let compiled = native_fixture::compile(
        fixture.path(),
        "git-counting-fixture",
        r#"
        use std::{
            env, fs::OpenOptions, io::Write, os::unix::{ffi::OsStrExt, process::CommandExt},
            process::{self, Command},
        };

        fn main() {
            let args: Vec<_> = env::args_os().skip(1).collect();
            let logged = (|| -> std::io::Result<()> {
                let mut log = OpenOptions::new().create(true).append(true)
                    .open(env::var_os("GIT_LOG").expect("fixture Git log"))?;
                writeln!(log, "{}", args.len())?;
                for arg in &args {
                    log.write_all(arg.as_bytes())?;
                    log.write_all(b"\n")?;
                }
                Ok(())
            })();
            if let Err(error) = logged {
                eprintln!("write fixture Git log: {error}");
            }

            let git = env::var_os("REAL_GIT").expect("real Git executable");
            let error = Command::new(git).args(args).exec();
            eprintln!("execute real Git: {error}");
            process::exit(if error.kind() == std::io::ErrorKind::NotFound { 127 } else { 126 });
        }
        "#,
    );
    fs::rename(compiled, &wrapper).expect("install Git counting wrapper");
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700))
        .expect("make Git wrapper executable");
    let real_git = installed_precheck_tool("git");
    let run = |root: &Path| {
        let _ = fs::remove_file(&git_log);
        let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__source-repository-prechecks", "--repo"])
            .arg(root)
            .env("PATH", &tools)
            .env("REAL_GIT", &real_git)
            .env("GIT_LOG", &git_log)
            .output()
            .expect("run the source precheck entry");
        let calls = fs::read_to_string(&git_log).expect("recorded Git invocation");
        (output, calls)
    };
    let expected_call = |root: &Path| {
        format!(
            "5\n-C\n{}\nrev-parse\n--is-inside-work-tree\n--show-prefix\n",
            root.display()
        )
    };

    let (root_output, root_calls) = run(&repo);
    assert_eq!(root_output.status.code(), Some(2));
    assert_eq!(
        root_output.stderr,
        b"missing or unsafe canonical precheck: .github/workflows/ci.yml\n"
    );
    assert_eq!(root_calls, expected_call(&repo));

    let (nested_output, nested_calls) = run(&nested);
    assert_eq!(nested_output.status.code(), Some(2));
    assert_eq!(
        nested_output.stderr,
        b"prechecks require the source Git worktree root\n"
    );
    assert_eq!(nested_calls, expected_call(&nested));

    let (outside_output, outside_calls) = run(&outside);
    assert_eq!(outside_output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&outside_output.stderr)
            .contains("prechecks require the source Git worktree root")
    );
    assert_eq!(
        outside_calls,
        expected_call(&outside.canonicalize().expect("fixture outside path"))
    );
}

#[cfg(unix)]
fn precheck_probe(scratch: &std::path::Path) -> std::path::PathBuf {
    use std::{env, path::Path};

    let probe = scratch.join("precheck-probe");
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/repository_precheck_probe.rs");
    let compiler = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let output = Command::new(compiler)
        .arg("--edition=2024")
        .arg(fixture)
        .arg("-o")
        .arg(&probe)
        .output()
        .expect("compile std-only precheck probe");
    assert!(output.status.success(), "{output:?}");
    probe
}

#[cfg(unix)]
fn compile_cold_prechecks(
    source: &std::path::Path,
    scratch: &std::path::Path,
) -> std::path::PathBuf {
    let binary = scratch.join("repository-prechecks");
    let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let output = Command::new(compiler)
        .arg("--edition=2024")
        .arg(source.join("tests/ci/repository-prechecks/src/main.rs"))
        .arg("-o")
        .arg(&binary)
        .current_dir(source)
        .output()
        .expect("compile dependency-free precheck launcher");
    assert!(output.status.success(), "{output:?}");
    binary
}

#[cfg(unix)]
fn installed_precheck_tool(name: &str) -> std::path::PathBuf {
    use std::env;

    env::split_paths(&env::var_os("PATH").expect("PATH"))
        .map(|directory| directory.join(name))
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("required fixture tool {name}"))
        .canonicalize()
        .expect("canonical fixture tool")
}

#[cfg(unix)]
#[test]
fn production_prechecks_preserve_order_first_failure_and_source_root() {
    use std::{fs, os::unix::fs::symlink, path::Path};

    let scratch = tempfile::tempdir().expect("prechecks fixture");
    let repo = scratch.path().join("source with spaces");
    repository(&repo);
    let repo = repo.canonicalize().expect("fixture root");
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("tool source root");
    let prechecks = compile_cold_prechecks(&source, scratch.path());
    let log = scratch.path().join("calls.log");
    let tools = scratch.path().join("path");
    fs::create_dir(&tools).expect("isolated PATH");
    symlink(installed_precheck_tool("git"), tools.join("git")).expect("fixture Git link");
    let probe = precheck_probe(scratch.path());
    let consumers = repo.join(".github/workflows/ci.yml");
    fs::create_dir_all(consumers.parent().unwrap()).expect("consumer fixture directory");
    fs::write(&consumers, "").expect("canonical consumer fixture path");

    let run = |arguments: &[&Path], fail: &str, tool_source: &Path| {
        let _ = fs::remove_file(&log);
        Command::new(&prechecks)
            .args(arguments)
            .current_dir(tool_source)
            .env("PATH", &tools)
            .env("PRECHECK_PROBE_LOG", &log)
            .env("PRECHECK_PROBE_REPO", &repo)
            .env("PRECHECK_PROBE_SOURCE", tool_source)
            .env("PRECHECK_PROBE_FAIL", fail)
            .output()
            .expect("run production prechecks")
    };
    let assert_failure_trace =
        |output: &std::process::Output, code: i32, reason: &str, phases: &[(&str, i32)]| {
            assert_eq!(output.status.code(), Some(code));
            let stderr = std::str::from_utf8(&output.stderr).expect("UTF-8 precheck trace");
            let mut trace = stderr.lines();
            for (index, &(phase, exit)) in phases.iter().enumerate() {
                assert_eq!(
                    trace.next(),
                    Some(format!("repository-precheck start phase={phase}").as_str())
                );
                if index + 1 == phases.len() {
                    assert_eq!(trace.next(), Some(reason));
                }
                let prefix =
                    format!("repository-precheck end phase={phase} exit={exit} elapsed_ms=");
                let elapsed = trace
                    .next()
                    .and_then(|line| line.strip_prefix(&prefix))
                    .expect("matching terminal phase diagnostic");
                assert!(elapsed.parse::<u128>().is_ok(), "{elapsed:?}");
            }
            assert_eq!(trace.next(), None, "{stderr}");
        };
    let repo_args = [Path::new("--repo"), repo.as_path()];
    let missing_cargo = run(&repo_args, "", &source);
    assert_failure_trace(
        &missing_cargo,
        127,
        "documentation budget requires Cargo from the workspace Rust toolchain",
        &[("source-validation", 0), ("documentation-budget", 127)],
    );
    assert!(!log.exists());

    symlink(&probe, tools.join("cargo")).expect("Cargo phase probe");

    for (fail, status, expected) in [
        ("", 0, "budget\ncrlf\ncandidate\nconsumers\npins\n"),
        ("budget", 23, "budget\n"),
        ("crlf", 23, "budget\ncrlf\n"),
        ("candidate", 23, "budget\ncrlf\ncandidate\n"),
        ("consumers", 23, "budget\ncrlf\ncandidate\nconsumers\n"),
        ("pins", 23, "budget\ncrlf\ncandidate\nconsumers\npins\n"),
    ] {
        let output = run(&repo_args, fail, &source);
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        assert_eq!(fs::read_to_string(&log).unwrap(), expected);
    }

    let nested = repo.join("tests");
    fs::create_dir_all(nested.join("ci")).expect("fixture nested source directory");
    let bad_root = run(&[Path::new("--repo"), &nested], "", &source);
    assert_failure_trace(
        &bad_root,
        2,
        "prechecks require the source Git worktree root",
        &[("source-validation", 2)],
    );
    assert!(!log.exists());
    let default = run(&[], "", &repo);
    assert_eq!(default.status.code(), Some(0), "{default:?}");
    assert_eq!(
        fs::read_to_string(&log).unwrap(),
        "budget\ncrlf\ncandidate\nconsumers\npins\n"
    );

    fs::remove_file(consumers).expect("remove consumer fixture");
    let missing = run(&repo_args, "", &source);
    assert_failure_trace(
        &missing,
        2,
        "missing or unsafe canonical precheck: .github/workflows/ci.yml",
        &[("source-validation", 2)],
    );
    assert!(!log.exists());
}

#[cfg(unix)]
#[test]
fn production_workflow_failure_stops_prechecks_in_cold_and_prebuilt_routes() {
    use std::{fs, os::unix::fs::symlink, path::Path};

    let scratch = tempfile::tempdir().expect("workflow convergence fixture");
    let repo = scratch.path().join("source with spaces");
    repository(&repo);
    let repo = repo.canonicalize().expect("fixture root");
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("tool source");
    let prechecks = compile_cold_prechecks(&source, scratch.path());
    for name in [
        ".github/workflows/ci.yml",
        "crates/cockpit-cli/src/local_repository_gates.rs",
        "crates/cockpit-cli/src/local_repository_gates/hosted.rs",
        "crates/cockpit-cli/src/repository_gate_report.rs",
    ] {
        let path = repo.join(name);
        fs::create_dir_all(path.parent().unwrap()).expect("fixture input directory");
        fs::write(path, "").expect("fixture input before first source-facts phase");
    }

    let tools = scratch.path().join("path");
    fs::create_dir(&tools).expect("isolated PATH");
    symlink(installed_precheck_tool("git"), tools.join("git")).expect("fixture Git link");
    let probe = precheck_probe(scratch.path());
    symlink(&probe, tools.join("cargo")).expect("Cargo phase probe");
    let prebuilt = tools.join("prebuilt runtime");
    symlink(&probe, &prebuilt).expect("prebuilt source-facts executable");

    for (runtime, facts, local_facts) in [
        (None, "cold-facts", "cold-local-facts"),
        (Some(&prebuilt), "prebuilt-facts", "prebuilt-local-facts"),
    ] {
        for (failure, expected) in [
            ("windows", "windows\n".to_owned()),
            ("impact", "windows\nimpact\n".to_owned()),
            (facts, format!("windows\nimpact\n{facts}\n")),
        ] {
            let run = |command: &mut Command, log: &Path, fail: &str| {
                command
                    .current_dir(&repo)
                    .env("PATH", &tools)
                    .env("PRECHECK_PROBE_REPO", &repo)
                    .env("PRECHECK_PROBE_SOURCE", &repo)
                    .env("PRECHECK_PROBE_LOG", log)
                    .env("PRECHECK_PROBE_FAIL", fail)
                    .env(
                        "PRECHECK_PROBE_FULL_EXECUTABLE",
                        env!("CARGO_BIN_EXE_ai-cockpit"),
                    )
                    .env_remove("AI_COCKPIT_LOCAL_CONVERGENCE_BIN");
                if let Some(runtime) = runtime {
                    command.env("AI_COCKPIT_LOCAL_CONVERGENCE_BIN", runtime);
                }
                let output = command.output().expect("run workflow convergence");
                assert_eq!(
                    output.status.code(),
                    Some(23),
                    "{facts}/{failure}: {output:?}"
                );
                fs::read_to_string(log).expect("read ordered calls")
            };
            let log = scratch.path().join(format!("{facts}-{failure}"));
            let mut cold = Command::new(&prechecks);
            cold.args([Path::new("--repo"), repo.as_path()]);
            assert_eq!(
                run(&mut cold, &log, failure),
                format!("budget\ncrlf\ncandidate\n{expected}")
            );

            let log = scratch.path().join(format!("native-{facts}-{failure}"));
            let mut native = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
            native
                .args(["__workflow-source-facts", "--repo"])
                .arg(&repo)
                .arg("full-convergence");
            let local_failure = if failure == facts {
                local_facts
            } else {
                failure
            };
            assert_eq!(
                run(&mut native, &log, local_failure),
                expected.replace(facts, local_facts)
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn controls_validate_acceptance_id_before_recording_unverified_plan_without_python() {
    let temporary = tempfile::tempdir().expect("fixture root");
    let tools = python_free_path();

    for (acceptance, valid) in [("S01-long-scenario", false), ("S01", true)] {
        let repo = temporary.path().join(acceptance);
        repository(&repo);
        let run = |args: &[&str]| {
            Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
                .args(args)
                .args(["--repo", repo.to_str().expect("repository path")])
                .env("PATH", tools.path())
                .current_dir(&repo)
                .output()
                .expect("run actual Runtime")
        };
        let attached = run(&["attach"]);
        assert!(attached.status.success(), "{attached:?}");
        let id = "WI-PRECHECK-ID";
        let started = run(&[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            id,
            "--intent",
            "fixture planning",
            "--goal",
            "validate planned mapping before execution",
            "--scope",
            ".ai/**",
            "--acceptance",
            &format!("{acceptance}: fixture criterion"),
        ]);
        assert!(started.status.success(), "{started:?}");

        let active = repo.join(".ai/work-items/active");
        let summary_path = active.join(format!("{id}.summary.json"));
        let before = std::fs::read(&summary_path).expect("read initial summary");
        let payload = serde_json::json!({
            "acceptanceEvidence": [{
                "acceptanceId": acceptance,
                "evidence": [{
                    "type": "plan",
                    "path": format!(".ai/work-items/active/{id}.contract.json"),
                    "locator": "/acceptanceCriteria/0",
                    "verification": "unverified"
                }]
            }],
            "intentAlignment": {"state": "unknown", "reason": "fixture implementation not executed"}
        });
        let input = temporary.path().join(format!("{acceptance}.json"));
        std::fs::write(&input, payload.to_string()).expect("write planned controls input");
        let recorded = run(&[
            "work-item",
            "controls",
            "--id",
            id,
            "--input",
            input.to_str().expect("controls input path"),
        ]);
        let after = std::fs::read(&summary_path).expect("read resulting summary");
        if valid {
            assert!(recorded.status.success(), "{recorded:?}");
            let summary: serde_json::Value = serde_json::from_slice(&after).expect("summary JSON");
            assert_eq!(
                summary["acceptanceEvidence"][0]["evidence"][0]["verification"],
                "unverified"
            );
        } else {
            assert_eq!(recorded.status.code(), Some(1), "{recorded:?}");
            assert!(
                String::from_utf8_lossy(&recorded.stderr).contains("acceptance_id_invalid"),
                "{recorded:?}"
            );
            assert_eq!(before, after);
        }
    }
}

#[cfg(unix)]
#[test]
fn admitted_managed_entry_stops_at_missing_source_precheck_without_evidence() {
    use std::fs;

    let fixture = tempfile::tempdir().expect("managed verification fixture");
    let repo = fixture.path().join("repository");
    repository(&repo);
    fs::write(repo.join("sample.txt"), "ordinary fixture\n").expect("fixture source");
    git(&repo, &["add", "sample.txt"]);
    git(&repo, &["commit", "-qm", "fixture source"]);

    let tools = python_free_path();
    for name in ["bash", "sh", "dash", "rbash", "zsh", "ksh"] {
        let path = tools.path().join(name);
        if fs::symlink_metadata(&path).is_ok() {
            fs::remove_file(path).expect("remove shell from fixture PATH");
        }
    }

    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let run = |args: &[&str]| {
        Command::new(binary)
            .args(args)
            .arg("--repo")
            .arg(&repo)
            .current_dir(&repo)
            .env("PATH", tools.path())
            .env("GIT_ALLOW_PROTOCOL", "file")
            .output()
            .expect("run managed verification Runtime")
    };
    let attached = run(&["attach"]);
    assert!(attached.status.success(), "{attached:?}");
    git(&repo, &["add", "-f", ".ai"]);
    git(&repo, &["commit", "-qm", "attach fixture"]);

    let id = "WI-900009-managed-proof";
    let started = run(&[
        "start",
        "--deliverable",
        "repository_work",
        "--id",
        id,
        "--intent",
        "Check managed local verification",
        "--goal",
        "Run the declared ordinary whitespace check",
        "--scope",
        "sample.txt",
        "--acceptance",
        "S01: The whitespace check completes",
        "--verification",
        "git diff --check",
        "--prepare",
    ]);
    assert!(started.status.success(), "{started:?}");

    let controls = fixture.path().join("controls.json");
    fs::write(
        &controls,
        serde_json::json!({
            "acceptanceEvidence": [{"acceptanceId": "S01", "evidence": [{
                "type": "plan", "path": "sample.txt", "locator": "fixture file",
                "verification": "unverified"
            }]}],
            "intentAlignment": {
                "state": "resolved", "evidence": ["sample.txt"],
                "reason": "The fixture will run only the declared local whitespace check."
            }
        })
        .to_string(),
    )
    .expect("write fixture planning input");
    let recorded = run(&[
        "work-item",
        "controls",
        "--id",
        id,
        "--input",
        controls.to_str().expect("fixture controls path"),
    ]);
    assert!(recorded.status.success(), "{recorded:?}");

    let status = run(&["work-item", "status", "--id", id, "--json"]);
    assert!(status.status.success(), "{status:?}");
    let status: serde_json::Value = serde_json::from_slice(&status.stdout).expect("fixture status");
    assert!(
        status["safeActions"]
            .as_array()
            .expect("admitted actions")
            .contains(&serde_json::json!("run_verification")),
        "{status}"
    );

    let summary = repo.join(format!(".ai/work-items/active/{id}.summary.json"));
    let before = fs::read(&summary).expect("read admitted summary");
    let rejected = run(&[
        "verify-managed",
        "--runtime",
        binary,
        "--work-item",
        id,
        "--stage",
        "task",
    ]);
    assert_eq!(rejected.status.code(), Some(2), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr)
            .contains("missing or unsafe canonical precheck: .github/workflows/ci.yml")
    );
    assert!(rejected.stdout.is_empty(), "{rejected:?}");
    assert_eq!(fs::read(summary).expect("read unchanged summary"), before);
    assert!(
        !repo
            .join(format!(".ai/evidence/{id}.verification.json"))
            .exists()
    );
}

#[cfg(unix)]
#[test]
fn source_precheck_binds_exact_cargo_evidence_to_its_own_suite() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
        .expect("workspace root");
    let checkout = committed_source_checkout(root);
    let root = checkout.path().canonicalize().unwrap();
    for (label, accepted) in cargo_suite_evidence_fixture::CASES {
        let directory = python_free_path();
        std::fs::remove_file(directory.path().join("cargo")).expect("remove cargo link");
        let tools = directory.path().canonicalize().unwrap();
        cargo_suite_evidence_fixture::compile(&tools, accepted);
        let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__source-repository-prechecks", "--repo"])
            .arg(&root)
            .env("PATH", &tools)
            .current_dir(&root)
            .output()
            .expect("execute source repository prechecks");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            output.status.code(),
            Some(if accepted { 0 } else { 1 }),
            "{label}: {output:?}"
        );
        assert!(
            stdout.contains(cargo_suite_evidence_fixture::SELECTOR),
            "{label}: {output:?}"
        );
        assert_eq!(
            stdout.contains("workflow convergence policy regression passed"),
            accepted
        );
        assert_eq!(
            stderr.contains("gate_test_execution_unconfirmed"),
            !accepted
        );
    }
}

#[cfg(unix)]
fn committed_source_checkout(root: &std::path::Path) -> tempfile::TempDir {
    let checkout = tempfile::tempdir().expect("isolated committed source checkout");
    let output = Command::new("git")
        .args(["clone", "--quiet", "--shared", "--no-checkout", "--"])
        .arg(root)
        .arg(checkout.path())
        .output()
        .expect("clone local source without network");
    assert!(output.status.success(), "{output:?}");
    git(
        checkout.path(),
        &["checkout", "--quiet", "--detach", "HEAD"],
    );
    checkout
}

#[cfg(unix)]
#[test]
fn candidate_diagnostic_binds_exact_cargo_evidence_without_authorizing_handoff() {
    use serde_json::Value;
    use std::{fs, path::Path};

    const GATE: &str = "ci_hci_verified_no_change_development";
    const INPUT: &str = "crates/cockpit-cli/tests/support/native_local_gate_process.rs";
    use native_fixture::candidate_case_trace::{Case, Trace};
    let trace = Trace::setup(Case::ExactCargoEvidence);
    let step = trace.step(1);
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let checkout = committed_source_checkout(&source);
    let root = checkout.path().canonicalize().unwrap();
    drop(step);
    let revision = || {
        let output = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    let step = trace.step(2);
    let base = revision();
    let input = root.join(INPUT);
    let previous = fs::read_to_string(&input).unwrap();
    fs::write(&input, format!("{previous}\n")).unwrap();
    git(&root, &["add", INPUT]);
    git(
        &root,
        &[
            "-c",
            "user.name=Gate fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "candidate evidence fixture",
        ],
    );
    let candidate = revision();
    assert_ne!(base, candidate);

    drop(step);
    let step = trace.step(3);
    let manifest: Value = serde_json::from_slice(
        cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
    )
    .unwrap();
    let gate = manifest["gates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["id"] == GATE)
        .unwrap();
    let registered: Vec<String> = serde_json::from_value(gate["command"].clone()).unwrap();
    let tail = registered.split(|arg| arg == "--").nth(1).unwrap();
    let names = tail
        .iter()
        .filter(|arg| arg.as_str() != "--exact")
        .collect::<Vec<_>>();
    assert_eq!(names.len(), 3);

    drop(step);
    let step = trace.step(4);
    let cargo_version = Command::new(env!("CARGO"))
        .arg("--version")
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(cargo_version.status.success(), "{cargo_version:?}");
    let cargo_version = String::from_utf8(cargo_version.stdout).unwrap();
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let sysroot = Command::new(rustc)
        .args(["--print", "sysroot"])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(sysroot.status.success(), "{sysroot:?}");
    let sysroot = String::from_utf8(sysroot.stdout).unwrap();
    let compiler = Path::new(sysroot.trim())
        .join("bin/rustc")
        .canonicalize()
        .unwrap();

    drop(step);
    for (label, accepted) in cargo_suite_evidence_fixture::CASES {
        let trace = trace.variant(accepted);
        let step = trace.step(5);
        let tools = tempfile::tempdir().unwrap();
        let tools_path = tools.path().canonicalize().unwrap();
        std::os::unix::fs::symlink(&compiler, tools_path.join("rustc")).unwrap();
        let marker = tools_path.join("observed-child.txt");
        drop(step);
        let step = trace.step(6);
        let positive = format!(
            "running 3 tests\n{}test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n",
            names
                .iter()
                .map(|name| format!("test {name} ... ok\n"))
                .collect::<String>()
        );
        let transcript = if accepted {
            positive
        } else {
            positive.replace("test result:", "running 0 tests\ntest result:")
        };
        let marker = marker.to_str().unwrap();
        let expected = &registered[1..];
        let body = format!(
            r#"fn main() {{
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args == ["--version"] {{
        print!("{{}}", {cargo_version:?});
        return;
    }}
    assert_eq!(args, {expected:?});
    std::fs::write({marker:?}, b"registered child returned zero").unwrap();
    print!("{{}}", {transcript:?});
}}"#
        );
        let cargo = native_fixture::compile(&tools_path, "cargo", &body);
        drop(step);
        let step = trace.step(7);
        let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .current_dir(&root)
            .args(["__source-repository-prechecks", "--repo"])
            .arg(&root)
            .args(["--candidate-base", &base, "--expected-head", &candidate])
            .arg("--candidate-cargo")
            .arg(cargo)
            .args(["--diagnose-from", GATE])
            .env_remove("GITHUB_ACTIONS")
            .env("COCKPIT_PRIVATE_CANDIDATE_PREPOLICY_TRACE", "1")
            .output()
            .unwrap();
        drop(step);
        native_fixture::candidate_case_trace::prepolicy(&trace, &output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        trace.result(
            output.status.code(),
            stdout.contains("candidate committed source policy passed:"),
            std::path::Path::new(marker).is_file(),
            stdout.contains("candidate pre-CI verified evidence:"),
        );
        let step = trace.step(8);
        assert!(
            stdout.contains(&format!(
                "candidate committed source policy passed: {base}..{candidate}"
            )),
            "{label}: {output:?}"
        );
        drop(step);
        let step = trace.step(9);
        assert_eq!(
            fs::read(marker).unwrap_or_default(),
            b"registered child returned zero",
            "{label}: {output:?}"
        );
        drop(step);
        let step = trace.step(10);
        assert_eq!(
            output.status.code(),
            Some(if accepted { 2 } else { 1 }),
            "{label}: {output:?}"
        );
        drop(step);
        let step = trace.step(11);
        assert_eq!(
            stdout.contains(&format!(
                "candidate diagnostic executed successfully: {GATE}"
            )),
            accepted
        );
        assert_eq!(
            stderr.contains("gate_test_execution_unconfirmed"),
            !accepted
        );
        assert!(!stdout.contains("candidate pre-CI verified evidence:"));
        if accepted {
            assert!(stdout.contains("full preflight pending; not push-ready"));
        } else {
            assert!(stdout.contains("candidate pre-CI interrupted evidence (not handoff)"));
        }
        drop(step);
    }
}
