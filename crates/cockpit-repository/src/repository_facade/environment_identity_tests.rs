use super::{
    RepositoryVerificationPolicy, RepositoryVerificationRequest,
    effective_verification_environment, effective_verification_timeout_seconds,
    execution_environment_digest_from_values,
};
use crate::execution_context::merge_execution_environment;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

fn digest(values: &[(&str, &str)]) -> String {
    execution_environment_digest_from_values(
        values
            .iter()
            .map(|(name, value)| (OsString::from(name), OsString::from(value))),
        Path::new("/tmp/ai-cockpit-environment-test"),
    )
    .expect("environment digest")
    .to_string()
}

#[test]
fn mise_session_metadata_does_not_invalidate_exact_reuse() {
    let first = digest(&[
        ("PATH", "/usr/bin"),
        ("PWD", "/repo"),
        ("_", "/usr/bin/time"),
        ("OLDPWD", "/repo-a"),
        ("SHLVL", "2"),
        ("__MISE_SESSION", "session-a"),
        ("__MISE_ORIG_PATH", "/usr/bin"),
        ("CODEX_SESSION_ID", "turn-a"),
        ("CODEX_THREAD_ID", "thread-a"),
    ]);
    let second = digest(&[
        ("PATH", "/usr/bin"),
        ("PWD", "/repo"),
        ("_", "/usr/bin/env"),
        ("OLDPWD", "/repo-b"),
        ("SHLVL", "3"),
        ("__MISE_SESSION", "session-b"),
        ("__MISE_ORIG_PATH", "/opt/bin"),
        ("CODEX_SESSION_ID", "turn-b"),
        ("CODEX_THREAD_ID", "thread-b"),
    ]);
    assert_eq!(first, second);
}

#[test]
fn command_environment_changes_still_invalidate_exact_reuse() {
    let first = digest(&[("PATH", "/usr/bin"), ("PWD", "/repo")]);
    let second = digest(&[("PATH", "/opt/toolchain"), ("PWD", "/repo")]);
    assert_ne!(first, second);
}

#[test]
fn cargo_verification_preserves_explicit_non_incremental_target() {
    let environment = effective_verification_environment(
        Path::new("/repo"),
        "cargo",
        vec![
            (OsString::from("HOME"), OsString::from("/Users/tester")),
            (
                OsString::from("CARGO_TARGET_DIR"),
                OsString::from("/repo/target"),
            ),
            (OsString::from("CARGO_INCREMENTAL"), OsString::from("1")),
        ],
    );
    let target = environment
        .iter()
        .find(|(name, _)| name == "CARGO_TARGET_DIR")
        .map(|(_, value)| value.to_string_lossy());
    assert_eq!(target.as_deref(), Some("/repo/target"));
    assert!(
        environment
            .iter()
            .any(|(name, value)| { name == "CARGO_INCREMENTAL" && value == "0" })
    );
}

#[test]
fn pinned_cargo_execution_preserves_inherited_target_directory() {
    let merged = merge_execution_environment(
        vec![
            (OsString::from("HOME"), OsString::from("/isolated/home")),
            (
                OsString::from("CARGO_TARGET_DIR"),
                OsString::from("/isolated/cargo/target"),
            ),
        ],
        vec![(
            OsString::from("DYLD_LIBRARY_PATH"),
            OsString::from("/staged/lib"),
        )],
    );
    let environment = effective_verification_environment(Path::new("/repo"), "cargo", merged);
    let target = environment
        .iter()
        .find(|(name, _)| name == "CARGO_TARGET_DIR")
        .map(|(_, value)| value.to_string_lossy());
    assert_eq!(target.as_deref(), Some("/isolated/cargo/target"));
    assert!(
        environment
            .iter()
            .any(|(name, value)| { name == "DYLD_LIBRARY_PATH" && value == "/staged/lib" })
    );
}

#[test]
fn non_cargo_verification_keeps_declared_environment() {
    let environment = effective_verification_environment(
        Path::new("/repo"),
        "python3",
        vec![
            (
                OsString::from("CARGO_TARGET_DIR"),
                OsString::from("/repo/target"),
            ),
            (OsString::from("CARGO_INCREMENTAL"), OsString::from("1")),
        ],
    );
    assert_eq!(environment[0].1, "/repo/target");
    assert_eq!(environment[1].1, "1");
}

#[test]
fn cargo_verification_defaults_to_checkout_specific_home_target_when_not_declared() {
    let root = tempfile::tempdir().expect("checkout");
    let other_root = tempfile::tempdir().expect("other checkout");
    let home = tempfile::tempdir().expect("absolute home");
    let home_path = home.path().to_path_buf();
    let environment = effective_verification_environment(
        root.path(),
        "cargo",
        vec![(OsString::from("HOME"), home_path.as_os_str().to_owned())],
    );
    let target = environment
        .iter()
        .find(|(name, _)| name == "CARGO_TARGET_DIR")
        .map(|(_, value)| PathBuf::from(value.to_owned()));
    let expected_target = home_path.join(".cache/ai-cockpit-verify-target");
    assert!(
        target
            .as_deref()
            .is_some_and(|path| path.starts_with(&expected_target))
    );
    assert_ne!(target.as_deref(), Some(expected_target.as_path()));
    let other_environment = effective_verification_environment(
        other_root.path(),
        "cargo",
        vec![(OsString::from("HOME"), home_path.as_os_str().to_owned())],
    );
    let other_target = other_environment
        .iter()
        .find(|(name, _)| name == "CARGO_TARGET_DIR")
        .map(|(_, value)| PathBuf::from(value.to_owned()));
    assert_ne!(target, other_target);
    assert!(
        environment
            .iter()
            .any(|(name, value)| { name == "CARGO_INCREMENTAL" && value == "0" })
    );
}

#[test]
fn empty_home_still_gets_an_absolute_checkout_specific_cargo_target() {
    let root = tempfile::tempdir().expect("checkout");
    let other_root = tempfile::tempdir().expect("other checkout");
    let target_for = |checkout: &Path| {
        effective_verification_environment(
            checkout,
            "cargo",
            vec![(OsString::from("HOME"), OsString::new())],
        )
        .into_iter()
        .find(|(name, _)| name == "CARGO_TARGET_DIR")
        .map(|(_, value)| PathBuf::from(value))
        .expect("derived target")
    };
    let target = target_for(root.path());
    assert!(
        target.is_absolute(),
        "target must not depend on process cwd: {target:?}"
    );
    assert_ne!(target, target_for(other_root.path()));
}

#[test]
fn cargo_package_selection_uses_one_timeout_policy_without_changing_argv() {
    let fixture = tempfile::tempdir().expect("checkout");
    for (program, args, explicit, expected) in [
        ("cargo", vec!["test", "-p", "scope-probe"], None, 600),
        ("cargo", vec!["test", "-pscope-probe"], None, 600),
        ("cargo.exe", vec!["test", "-p=scope-probe"], None, 600),
        ("cargo", vec!["test", "--package", "scope-probe"], None, 600),
        ("cargo", vec!["test", "--package=scope-probe"], None, 600),
        ("cargo", vec!["test", "--package="], None, 300),
        ("cargo", vec!["test", "--package"], None, 300),
        ("cargo", vec!["test", "-p", "--quiet"], None, 300),
        ("cargo", vec!["test", "--test", "scope-probe"], None, 300),
        ("cargo", vec!["test", "scope-probe"], None, 300),
        ("cargo", vec!["test", "--", "-pscope-probe"], None, 300),
        (
            "cargo",
            vec!["test", "--", "--package=scope-probe"],
            None,
            300,
        ),
        ("cargo", vec!["check", "-pscope-probe"], None, 300),
        ("runner", vec!["test", "-pscope-probe"], None, 300),
        ("cargo", vec!["test", "-pscope-probe"], Some(450), 450),
    ] {
        let request = RepositoryVerificationRequest {
            node_id: "package-test".into(),
            program: program.into(),
            args: args.iter().map(|arg| (*arg).into()).collect(),
            scope: Vec::new(),
            stage: "test".into(),
            runner: "local".into(),
            runtime_digest: "runtime".into(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: explicit,
            policy: RepositoryVerificationPolicy::NeverReuse,
        };
        assert_eq!(
            effective_verification_timeout_seconds(&request),
            expected,
            "{program} {args:?}"
        );
        let execution = crate::execution_context::build_repository_verification_command(
            fixture.path(),
            &request,
            None,
            cockpit_verification::VerificationReusePolicy::NeverReuse,
        );
        assert_eq!(execution.args, args);
        assert_eq!(execution.timeout_seconds(), expected);
        assert_eq!(execution.input_identity().args, args);
        assert_eq!(
            request.args, args,
            "policy must not rewrite execution arguments"
        );
    }
}

#[test]
fn cargo_package_selection_workspace_planner_preserves_transport_args() {
    let fixture = tempfile::tempdir().expect("checkout");
    let root = fixture.path();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"scope-probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(root.join("src/lib.rs"), "pub fn fixture() {}\n").unwrap();
    for (input, expected, shard) in [
        (
            vec!["test", "--workspace", "--", "--workspace"],
            vec!["test", "--package", "scope-probe", "--", "--workspace"],
            true,
        ),
        (
            vec!["test", "--", "--workspace"],
            vec!["test", "--", "--workspace"],
            false,
        ),
        (
            vec!["test", "--workspace", "-pscope-probe"],
            vec!["test", "--workspace", "-pscope-probe"],
            false,
        ),
    ] {
        let request = RepositoryVerificationRequest {
            node_id: "package-test".into(),
            program: "cargo".into(),
            args: input.iter().map(|arg| (*arg).into()).collect(),
            scope: Vec::new(),
            stage: "test".into(),
            runner: "local".into(),
            runtime_digest: "runtime".into(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        };
        let plan = crate::plan_repository_verification(root, &request).unwrap();
        assert_eq!(plan.coverage_manifest.is_some(), shard);
        assert_eq!(plan.requests.len(), 1);
        assert_eq!(plan.requests[0].args, expected);
    }
}

#[test]
fn cargo_executable_case_variant_keeps_package_deadline_and_target_isolation() {
    let root = tempfile::tempdir().expect("checkout");
    let request = RepositoryVerificationRequest {
        node_id: "package-test".into(),
        program: "Cargo.exe".into(),
        args: vec!["test".into(), "--package".into(), "cockpit-cli".into()],
        scope: Vec::new(),
        stage: "test".into(),
        runner: "local".into(),
        runtime_digest: "runtime".into(),
        base_commit: None,
        workers: 1,
        work_item_id: None,
        timeout_seconds: None,
        policy: RepositoryVerificationPolicy::NeverReuse,
    };
    assert_eq!(effective_verification_timeout_seconds(&request), 600);
    assert!(
        effective_verification_environment(root.path(), &request.program, Vec::new())
            .iter()
            .any(|(name, _)| name == "CARGO_TARGET_DIR")
    );
}

#[cfg(windows)]
#[test]
fn windows_mixed_case_explicit_cargo_target_takes_precedence() {
    let root = tempfile::tempdir().expect("checkout");
    let caller_target = root.path().join("caller-target");
    let environment = effective_verification_environment(
        root.path(),
        "cargo.exe",
        vec![
            (OsString::from("HOME"), root.path().as_os_str().to_owned()),
            (
                OsString::from("Cargo_Target_Dir"),
                caller_target.as_os_str().to_owned(),
            ),
        ],
    );
    let targets = environment
        .iter()
        .filter(|(name, _)| {
            name.to_string_lossy()
                .eq_ignore_ascii_case("CARGO_TARGET_DIR")
        })
        .collect::<Vec<_>>();
    assert_eq!(
        targets.len(),
        1,
        "Windows child env must have one target key"
    );
    assert_eq!(PathBuf::from(&targets[0].1), caller_target);
}

#[cfg(unix)]
#[test]
fn executable_linked_from_outside_its_install_prefix_keeps_a_pinned_identity() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let installed = tempfile::tempdir().expect("install prefix");
    let linked = tempfile::tempdir().expect("link directory");
    std::fs::create_dir(installed.path().join("bin")).expect("bin");
    let target = installed.path().join("bin/real-tool");
    std::fs::write(&target, b"#!/bin/sh\nexit 0\n").expect("tool");
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let alias = linked.path().join("tool");
    symlink(&target, &alias).expect("alias");
    let repository = tempfile::tempdir().expect("repository");

    let identity = crate::execution_context::resolved_executable_identity(
        repository.path(),
        alias.to_str().expect("utf-8 alias"),
    );

    assert!(identity.is_some(), "external alias lost its identity");
}

#[cfg(unix)]
fn write_tool(path: &Path) {
    use std::os::unix::fs::PermissionsExt;

    std::fs::write(path, b"#!/bin/sh\nexit 0\n").expect("tool");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("mode");
}

#[cfg(unix)]
#[test]
fn a_link_cannot_carry_a_program_across_the_repository_boundary() {
    use crate::execution_context::{executable_link_unconfirmed, resolved_executable_identity};
    use std::os::unix::fs::symlink;

    let repository = tempfile::tempdir().expect("repository");
    let outside = tempfile::tempdir().expect("outside");
    write_tool(&repository.path().join("inside-tool"));
    write_tool(&outside.path().join("unlisted-tool"));
    let into_repository = outside.path().join("alias");
    symlink(repository.path().join("inside-tool"), &into_repository).expect("inward link");
    symlink(
        outside.path().join("unlisted-tool"),
        repository.path().join("outward"),
    )
    .expect("outward link");
    std::fs::create_dir(repository.path().join("real")).expect("real directory");
    symlink(outside.path(), repository.path().join("through")).expect("directory link");

    for program in [
        into_repository.to_str().expect("utf-8"),
        "./outward",
        "through/unlisted-tool",
    ] {
        assert!(
            resolved_executable_identity(repository.path(), program).is_none(),
            "{program} was given an identity"
        );
        assert!(
            executable_link_unconfirmed(repository.path(), program),
            "{program} could still run by name"
        );
    }
    for program in ["./inside-tool", "sh"] {
        assert!(
            resolved_executable_identity(repository.path(), program).is_some(),
            "{program} lost its identity"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_repository_link_to_an_installed_tool_keeps_its_identity() {
    use std::os::unix::fs::symlink;

    let repository = tempfile::tempdir().expect("repository");
    let installed = std::fs::canonicalize("/bin/sh").expect("installed shell");
    symlink(installed, repository.path().join("shell")).expect("installed link");

    assert!(
        crate::execution_context::resolved_executable_identity(repository.path(), "./shell")
            .is_some()
    );
}

#[cfg(unix)]
#[test]
fn retargeting_a_link_changes_the_identity_even_with_identical_bytes() {
    use std::os::unix::fs::symlink;

    let repository = tempfile::tempdir().expect("repository");
    let outside = tempfile::tempdir().expect("outside");
    for name in ["first", "second"] {
        write_tool(&outside.path().join(name));
    }
    let alias = outside.path().join("tool");
    let digest = |target: &str| {
        let _ = std::fs::remove_file(&alias);
        symlink(outside.path().join(target), &alias).expect("alias");
        crate::execution_context::observed_executable_digest(
            repository.path(),
            alias.to_str().expect("utf-8 alias"),
        )
        .expect("observed identity")
    };

    assert_ne!(digest("first"), digest("second"));
}
