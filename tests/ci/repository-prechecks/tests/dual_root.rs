#![cfg(unix)]

use std::{
    env, fs,
    os::unix::fs::{PermissionsExt, symlink},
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

        let cargo = tools.join("cargo");
        fs::write(
            &cargo,
            r#"#!/bin/sh
set -eu
{
    printf '%s' "$(pwd -P)"
    printf '|%s' "$@"
    printf '\n'
} >> "$PRECHECK_LOG"
if [ "$1" = test ]; then
    if [ "${PRECHECK_FAIL_BINARY-}" = zero ]; then
        printf 'test result: ok. 0 passed; 0 failed;\n'
    else
        printf 'test result: ok. 1 passed; 0 failed;\n'
    fi
fi
if [ "${PRECHECK_FAIL_BINARY-}" = "$7" ]; then
    exit 31
fi
"#,
        )
        .unwrap();
        fs::set_permissions(&cargo, fs::Permissions::from_mode(0o700)).unwrap();
        Self {
            root,
            source,
            target,
            tools,
        }
    }

    fn run(&self, arguments: &[&Path], failing_binary: Option<&str>) -> Output {
        let original_path = env::var_os("PATH").unwrap();
        let path = env::join_paths(
            std::iter::once(self.tools.clone()).chain(env::split_paths(&original_path)),
        )
        .unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-repository-prechecks"));
        command
            .args(arguments)
            .current_dir(&self.source)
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
