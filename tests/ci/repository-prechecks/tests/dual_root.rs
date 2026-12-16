#![cfg(unix)]

use std::{
    env, fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

struct Fixture {
    root: PathBuf,
    source: PathBuf,
    target: PathBuf,
    tools: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = env::temp_dir().join(format!(
            "cockpit-prechecks-dual-root-{}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let source = root.join("source tool");
        let target = root.join("target checkout");
        let tools = root.join("tools");
        for directory in [&source, &target, &tools] {
            fs::create_dir_all(directory).unwrap();
        }
        assert!(
            Command::new("git")
                .args(["init", "--quiet", "--template="])
                .current_dir(&target)
                .status()
                .unwrap()
                .success()
        );
        let workflows = target.join(".github/workflows");
        fs::create_dir_all(&workflows).unwrap();
        fs::write(workflows.join("ci.yml"), "fixture\n").unwrap();

        let cargo_source = root.join("native-cargo.rs");
        fs::write(
            &cargo_source,
            r#"use std::{env, fs::OpenOptions, io::Write, process};
fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let mut log = OpenOptions::new().append(true).create(true)
        .open(env::var_os("PRECHECK_LOG").expect("fixture log")).unwrap();
    write!(log, "{}", env::current_dir().unwrap().canonicalize().unwrap().display()).unwrap();
    for arg in &args {
        write!(log, "|{arg}").unwrap();
    }
    writeln!(log).unwrap();
    let failing_binary = env::var("PRECHECK_FAIL_BINARY").unwrap_or_default();
    if args[0] == "test" {
        let candidate = args.get(5).is_some_and(|argument| argument.starts_with("gate_plan::"));
        let passed = u8::from(failing_binary != if candidate { "zero-candidate" } else { "zero" });
        if candidate && passed == 1 {
            println!("test {} ... ok", args[5]);
        }
        println!("test result: ok. {passed} passed; 0 failed; 0 ignored;");
    }
    if failing_binary == args[6] || (args[0] == "test" && failing_binary == args[5]) {
        std::io::stdout().flush().unwrap();
        process::exit(31);
    }
}"#,
        )
        .unwrap();
        let compiled = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .args(["--edition=2024", "-D", "warnings"])
            .arg(&cargo_source)
            .arg("-o")
            .arg(tools.join("cargo"))
            .output()
            .expect("compile native Cargo fixture");
        assert!(compiled.status.success(), "{compiled:?}");
        Self {
            root,
            source,
            target,
            tools,
        }
    }

    fn run(&self, arguments: &[&Path], failing_binary: Option<&str>) -> Output {
        self.run_from(&self.source, arguments, failing_binary)
    }

    fn run_from(
        &self,
        checkout: &Path,
        arguments: &[&Path],
        failing_binary: Option<&str>,
    ) -> Output {
        let original_path = env::var_os("PATH").unwrap();
        let path = env::join_paths(
            std::iter::once(self.tools.clone()).chain(env::split_paths(&original_path)),
        )
        .unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-repository-prechecks"));
        command
            .args(arguments)
            .current_dir(checkout)
            .env("PATH", path)
            .env("PRECHECK_LOG", self.root.join("commands"));
        if let Some(binary) = failing_binary {
            command.env("PRECHECK_FAIL_BINARY", binary);
        }
        command.output().unwrap()
    }

    fn commands(&self) -> String {
        fs::read_to_string(self.root.join("commands")).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn source_only_checks_root_and_workflow_without_launching_child_cargo() {
    let fixture = Fixture::new();
    let mode = Path::new("source-only");
    let option = Path::new("--repo");
    let safe = fixture.run(&[mode, option, &fixture.target], None);
    assert!(safe.status.success(), "{safe:?}");
    let nested = fixture.target.join(".github");
    let not_root = fixture.run(&[mode, option, &nested], None);
    assert_eq!(not_root.status.code(), Some(2), "{not_root:?}");
    let workflow = fixture.target.join(".github/workflows/ci.yml");
    fs::remove_file(&workflow).unwrap();
    let missing = fixture.run(&[mode, option, &fixture.target], None);
    assert_eq!(missing.status.code(), Some(2), "{missing:?}");
    symlink(fixture.root.join("outside"), &workflow).unwrap();
    let linked = fixture.run(&[mode, option, &fixture.target], None);
    assert_eq!(linked.status.code(), Some(2), "{linked:?}");
    assert!(!fixture.root.join("commands").exists());
}

#[test]
fn bootstraps_readers_in_tool_checkout_and_convergence_in_target_checkout() {
    let fixture = Fixture::new();
    let output = fixture.run(&[Path::new("--repo"), &fixture.target], None);
    assert!(output.status.success(), "{output:?}");
    let source = fixture.source.canonicalize().unwrap();
    let target = fixture.target.canonicalize().unwrap();
    assert_eq!(
        fixture.commands().lines().collect::<Vec<_>>(),
        [
            format!(
                "{source}|run|--locked|--quiet|-p|cockpit-verification|--bin|cockpit-documentation-reader|--|{target}|--budget-only",
                source = source.display(),
                target = target.display()
            ),
            format!(
                "{target}|test|--locked|--quiet|-p|cockpit-verification|--lib|resource_finalization_documents::tests::bounded_current_registration_is_accepted_but_historical_claim_is_not|--|--exact",
                target = target.display()
            ),
            format!(
                "{target}|test|--locked|-p|cockpit-verification|--lib|gate_plan::tests::canonical_candidate_checks_keep_their_local_coverage|--|--exact",
                target = target.display()
            ),
            format!(
                "{target}|run|--locked|--quiet|-p|cockpit-cli|--bin|ai-cockpit|--|__workflow-source-facts|--repo|{target}|full-shared-convergence",
                target = target.display()
            ),
            format!(
                "{source}|run|--locked|--quiet|-p|cockpit-verification|--bin|cockpit-action-runtime-policy|--|{target}",
                source = source.display(),
                target = target.display()
            ),
        ]
    );
}

#[test]
fn registered_prerequisite_runs_all_other_checks_without_executing_convergence() {
    let fixture = Fixture::new();
    let mode = Path::new("registered-repository-prechecks");
    let extra = fixture.run_from(
        &fixture.target,
        &[mode, Path::new("--repo"), &fixture.source],
        None,
    );
    assert_eq!(extra.status.code(), Some(2), "{extra:?}");
    assert!(!fixture.root.join("commands").exists());

    let registered = fixture.run_from(&fixture.target, &[mode], None);
    assert!(registered.status.success(), "{registered:?}");
    let trace = String::from_utf8_lossy(&registered.stderr);
    let phases = trace
        .lines()
        .filter_map(|line| line.strip_prefix("repository-precheck start phase="))
        .collect::<Vec<_>>();
    assert_eq!(
        phases,
        [
            "source-validation",
            "documentation-budget",
            "crlf-regression",
            "candidate-registration",
            "action-runtime-policy",
        ]
    );
    let registered_commands = fixture.commands();
    assert_eq!(registered_commands.lines().count(), 4);
    assert!(registered_commands.contains("|cockpit-documentation-reader|"));
    assert!(registered_commands.contains("|resource_finalization_documents::tests::"));
    assert!(registered_commands.contains("|gate_plan::tests::"));
    assert!(registered_commands.contains("|cockpit-action-runtime-policy|"));
    assert!(!registered_commands.contains("full-shared-convergence"));

    fs::remove_file(fixture.root.join("commands")).unwrap();
    let comprehensive = fixture.run_from(&fixture.target, &[], None);
    assert!(comprehensive.status.success(), "{comprehensive:?}");
    let direct = fixture.commands();
    assert_eq!(direct.matches("|full-shared-convergence\n").count(), 1);
    let other_direct = direct
        .lines()
        .filter(|line| !line.ends_with("|full-shared-convergence"))
        .collect::<Vec<_>>();
    assert_eq!(
        registered_commands.lines().collect::<Vec<_>>(),
        other_direct
    );
}

#[test]
fn rejects_unsafe_target_before_cargo_and_propagates_first_failed_step() {
    let fixture = Fixture::new();
    let target_argument = Path::new("--repo");
    let nested = fixture.target.join(".github");
    let bad_path = fixture.run(&[target_argument, &nested], None);
    assert_eq!(bad_path.status.code(), Some(2), "{bad_path:?}");
    assert!(String::from_utf8_lossy(&bad_path.stderr).contains("source Git worktree root"));
    let workflow = fixture.target.join(".github/workflows/ci.yml");
    fs::remove_file(&workflow).unwrap();
    symlink(fixture.root.join("outside"), &workflow).unwrap();
    let linked = fixture.run(&[target_argument, &fixture.target], None);
    assert_eq!(linked.status.code(), Some(2), "{linked:?}");
    assert!(
        String::from_utf8_lossy(&linked.stderr).contains("missing or unsafe canonical precheck")
    );
    let duplicate = fixture.run(
        &[
            target_argument,
            &fixture.target,
            target_argument,
            &fixture.target,
        ],
        None,
    );
    assert_eq!(duplicate.status.code(), Some(2), "{duplicate:?}");
    assert!(String::from_utf8_lossy(&duplicate.stderr).contains("exactly one nonempty --repo"));
    assert!(!fixture.root.join("commands").exists());

    fs::remove_file(&workflow).unwrap();
    fs::write(&workflow, "fixture\n").unwrap();
    let failed = fixture.run(
        &[target_argument, &fixture.target],
        Some("cockpit-documentation-reader"),
    );
    assert_eq!(failed.status.code(), Some(31), "{failed:?}");
    let commands = fixture.commands();
    assert_eq!(commands.lines().count(), 1);
    assert!(commands.contains("|cockpit-documentation-reader|"));
}

#[test]
fn refuses_to_treat_an_empty_crlf_regression_as_green() {
    let fixture = Fixture::new();
    let result = fixture.run(&[Path::new("--repo"), &fixture.target], Some("zero"));
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("CRLF regression must pass exactly one test")
    );
    assert_eq!(fixture.commands().lines().count(), 2);
}

#[test]
fn refuses_to_treat_an_empty_candidate_registration_as_green() {
    let fixture = Fixture::new();
    let result = fixture.run(
        &[Path::new("--repo"), &fixture.target],
        Some("zero-candidate"),
    );
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("candidate registration regression must pass exactly one named test")
    );
    assert_eq!(fixture.commands().lines().count(), 3);
}

#[test]
fn failed_candidate_registration_points_to_the_authority_and_retry_entry() {
    let fixture = Fixture::new();
    let test = "gate_plan::tests::canonical_candidate_checks_keep_their_local_coverage";
    let result = fixture.run(&[Path::new("--repo"), &fixture.target], Some(test));
    assert_eq!(result.status.code(), Some(31), "{result:?}");
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
        error.contains(
            "Fix its authoritative registration in tests/ci/repository_gate_manifest.json"
        )
    );
    assert!(
        error.contains(
            "restore the required coverage there instead of copying a second command list"
        )
    );
    assert!(error.contains("cargo run --locked --offline --quiet --manifest-path tests/ci/repository-prechecks/Cargo.toml"));
    assert_eq!(fixture.commands().lines().count(), 3);
}
