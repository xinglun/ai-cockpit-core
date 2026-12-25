#[path = "../../crates/cockpit-cli/src/shell_exit_status.rs"]
mod shell_exit_status;

#[path = "../../crates/cockpit-verification/src/workflow_structure/test_git_environment.rs"]
mod test_git_environment;

#[path = "../../crates/cockpit-verification/src/workflow_structure/test_temp_environment.rs"]
mod test_temp_environment;

#[path = "workflow-tools/local_role_batch.rs"]
mod local_role_batch;
#[path = "workflow-tools/mac_parallel.rs"]
mod mac_parallel;
#[path = "workflow-tools/mac_rust_tools.rs"]
mod mac_rust_tools;
#[path = "workflow-tools/quality_summary.rs"]
mod quality_summary;
#[path = "workflow-tools/release_failure.rs"]
mod release_failure;

use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const TRUSTED_INPUTS: &[&str] = &[
    "rust-toolchain.toml",
    "tests/ci/workflow-tools.rs",
    "crates/cockpit-verification/src/workflow_structure/test_git_environment.rs",
    "crates/cockpit-verification/src/workflow_structure/test_temp_environment.rs",
    "crates/cockpit-verification/src/workflow_structure/hosted_runner_temp.rs",
    "tests/ci/release-platform-profile.json",
    "crates/cockpit-release/src/remote_tag.rs",
    "crates/cockpit-release/src/lower_hex.rs",
    "crates/cockpit-core/src/lower_hex.rs",
    "crates/cockpit-core/src/lower_hex_rule.rs",
    "tests/ci/workflow-tools",
    "tests/ci/gate-plan-artifact",
    "tests/ci/release-close-deadline",
    "crates/cockpit-cli/src/zip_directory.rs",
    "crates/cockpit-cli/src/windows_suite_aggregation.rs",
    "crates/cockpit-cli/src/no_warnings.rs",
    "crates/cockpit-cli/src/shell_exit_status.rs",
    "crates/cockpit-cli/src/ci_failure_record.rs",
    "crates/cockpit-cli/src/ci_token.rs",
    "crates/cockpit-cli/src/ci_revision_syntax.rs",
];
const ARTIFACT_MANIFEST: &str = "tests/ci/gate-plan-artifact/Cargo.toml";

fn workflow_summary(platform: quality_summary::Platform) -> Result<i32> {
    if quality_summary::run(platform).is_err() {
        eprintln!("Quality summary unavailable; inspect the job timeline and published evidence.");
    }
    Ok(0)
}

fn path(key: &str) -> Result<PathBuf> {
    Ok(PathBuf::from(
        env::var_os(key)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("{key} missing"))?,
    ))
}

fn exit_code(status: ExitStatus) -> i32 {
    shell_exit_status::shell_exit_code(&status)
}

fn status(command: &mut Command) -> Result<i32> {
    Ok(exit_code(command.status()?))
}

fn verify_source(source: &Path, expected: &str) -> Result<()> {
    let canonical = source.canonicalize()?;
    let git = |args: &[&str]| {
        Command::new("git")
            .current_dir(&canonical)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_COMMON_DIR")
            .args(args)
            .output()
    };
    let top = git(&["rev-parse", "--show-toplevel"])?;
    let revision = git(&["rev-parse", "--verify", "HEAD"])?;
    if !top.status.success()
        || Path::new(std::str::from_utf8(&top.stdout)?.trim_end()).canonicalize()? != canonical
        || !revision.status.success()
        || std::str::from_utf8(&revision.stdout)?.trim() != expected
        || expected.is_empty()
    {
        return Err("workflow source checkout does not match GITHUB_WORKFLOW_SHA".into());
    }
    let mut inputs = vec![
        "status",
        "--porcelain",
        "--untracked-files=all",
        "--ignored=matching",
        "--",
    ];
    inputs.extend_from_slice(TRUSTED_INPUTS);
    let status = git(&inputs)?;
    if !status.status.success() || !status.stdout.is_empty() {
        return Err("immutable CI tool inputs are not clean".into());
    }
    Ok(())
}

fn append_path(destination: &str, name: &str, value: &Path, suffix: &str) -> Result<()> {
    let value = value.to_str().ok_or("CI tool path is not UTF-8")?;
    if value.contains(['\n', '\r']) {
        return Err("CI tool path must be a single line".into());
    }
    writeln!(
        fs::OpenOptions::new()
            .append(true)
            .open(path(destination)?)?,
        "{name}={value}{suffix}"
    )?;
    Ok(())
}

#[derive(Clone, Copy)]
enum Tools {
    Quality,
    WindowsAggregate,
    Mac,
    Oracle,
}

impl Tools {
    fn checkout(self) -> &'static str {
        match self {
            Self::Quality => "target/quality-workflow-source",
            Self::WindowsAggregate => "windows-aggregate-source",
            Self::Mac => "target/mac-workflow-source",
            Self::Oracle => "target/oracle-workflow-source",
        }
    }

    fn target_name(self) -> &'static str {
        match self {
            Self::Quality => "ci-quality-tools",
            Self::WindowsAggregate => "ci-windows-aggregate-tools",
            Self::Mac => "ci-mac-tools",
            Self::Oracle => "ci-oracle-tools",
        }
    }

    fn bins(self) -> &'static [&'static str] {
        match self {
            Self::Quality => &["cockpit-gate-plan-artifact", "cockpit-ci-revision-binding"],
            Self::WindowsAggregate => &["cockpit-windows-suite-aggregate"],
            Self::Mac => &[
                "cockpit-ci-build-warning-runner",
                "cockpit-ci-revision-binding",
                "cockpit-macos-cargo-child-observer",
                "cockpit-macos-cargo-observation-plan",
                "cockpit-macos-rustdoc-population",
            ],
            Self::Oracle => &["cockpit-ci-build-warning-runner"],
        }
    }
}

fn build_tools(
    tools: Tools,
    workspace: &Path,
    runner: &Path,
    mac_rust: Option<&mac_rust_tools::Tools>,
) -> Result<(i32, PathBuf)> {
    let source = workspace.join(tools.checkout());
    verify_source(&source, &env::var("GITHUB_WORKFLOW_SHA")?)?;
    let target = runner.join(tools.target_name());
    let manifest = source.join(ARTIFACT_MANIFEST);
    if let Some(rust) = mac_rust
        && matches!(tools, Tools::Mac)
    {
        let code = status(
            rust.cargo_command()
                .current_dir(runner)
                .args([
                    "fetch",
                    "--locked",
                    "--target",
                    mac_parallel::native_host()?,
                ])
                .arg("--manifest-path")
                .arg(&manifest),
        )?;
        if code != 0 {
            return Ok((code, target.join("release")));
        }
    }
    let mut build = match mac_rust {
        Some(rust) => rust.cargo_command(),
        None => Command::new("cargo"),
    };
    build
        .current_dir(runner)
        .args(["build", "--quiet", "--locked", "--manifest-path"])
        .arg(manifest)
        .arg("--target-dir")
        .arg(&target);
    if matches!(tools, Tools::Mac) {
        build.args(["--offline", "--release"]);
    }
    for bin in tools.bins() {
        build.args(["--bin", bin]);
    }
    Ok((
        status(&mut build)?,
        target.join(if matches!(tools, Tools::Mac) {
            "release"
        } else {
            "debug"
        }),
    ))
}

fn suite_success() -> Result<()> {
    let expected = if env::var("WINDOWS_SELECTED_SUITES").as_deref() == Ok("[]") {
        "skipped"
    } else {
        "success"
    };
    if env::var("SUITES_RESULT").as_deref() != Ok(expected) {
        return Err("Windows matrix did not complete successfully".into());
    }
    Ok(())
}

fn execute_tools(tools: Tools) -> Result<i32> {
    if matches!(tools, Tools::WindowsAggregate) {
        suite_success()?;
    }
    let workspace = path("GITHUB_WORKSPACE")?;
    let runner = path("RUNNER_TEMP")?;
    let mac_rust = matches!(tools, Tools::Mac)
        .then(mac_rust_tools::Tools::resolve)
        .transpose()?;
    let (code, bin) = build_tools(tools, &workspace, &runner, mac_rust.as_ref())?;
    if code != 0 {
        return Ok(code);
    }
    match tools {
        Tools::Quality => {
            let code = status(
                Command::new(bin.join("cockpit-gate-plan-artifact"))
                    .current_dir(&runner)
                    .arg(runner.join("ci-gate-plan-download"))
                    .arg(workspace)
                    .arg(path("GITHUB_OUTPUT")?)
                    .arg("--identify-tested-impact-binder"),
            )?;
            if code == 0 {
                append_path(
                    "GITHUB_OUTPUT",
                    "revision_binder",
                    &bin.join("cockpit-ci-revision-binding"),
                    "",
                )?;
            }
            Ok(code)
        }
        Tools::WindowsAggregate => {
            status(Command::new(bin.join("cockpit-windows-suite-aggregate")).current_dir(&runner))
        }
        Tools::Mac => {
            let rust = mac_rust.ok_or("missing installed Mac Rust toolchain")?;
            rust.export()?;
            append_path(
                "GITHUB_ENV",
                "CI_MAC_WARNING_RUNNER",
                &bin.join("cockpit-ci-build-warning-runner"),
                "",
            )?;
            append_path(
                "GITHUB_ENV",
                "CI_MAC_REVISION_BINDER",
                &bin.join("cockpit-ci-revision-binding"),
                "",
            )?;
            for (name, executable) in [
                (
                    "CI_MAC_CHILD_OBSERVER",
                    "cockpit-macos-cargo-child-observer",
                ),
                ("CI_MAC_PLAN", "cockpit-macos-cargo-observation-plan"),
                ("CI_MAC_POPULATION", "cockpit-macos-rustdoc-population"),
            ] {
                append_path("GITHUB_ENV", name, &bin.join(executable), "")?;
            }
            Ok(0)
        }
        Tools::Oracle => {
            status(Command::new(bin.join("cockpit-ci-build-warning-runner")).current_dir(&runner))
        }
    }
}

fn available_kib(output: &[u8]) -> Option<&str> {
    let field = std::str::from_utf8(output)
        .ok()?
        .lines()
        .nth(1)?
        .split_whitespace()
        .nth(3)?;
    field
        .bytes()
        .all(|byte| byte.is_ascii_digit())
        .then_some(field)
}

fn disk_telemetry() {
    let sample = path("GITHUB_WORKSPACE").ok().and_then(|workspace| {
        Command::new("df")
            .arg("-Pk")
            .arg(workspace)
            .stderr(Stdio::null())
            .output()
            .ok()
    });
    let free = sample
        .as_ref()
        .filter(|value| value.status.success())
        .and_then(|value| available_kib(&value.stdout))
        .unwrap_or("unknown");
    println!("workspace_free_kib={free}");
}

fn mac_temp() -> Result<()> {
    let root = test_temp_environment::mac_test_temp_root(true)?;
    append_path("GITHUB_ENV", "TMPDIR", &root, "/")
}

fn mac_precompile() -> Result<i32> {
    let mut command = Command::new(path("CI_MAC_WARNING_RUNNER")?);
    let output = fs::File::create(path("RUNNER_TEMP")?.join("mac-workspace-build.jsonl"))?;
    let code = status(
        command
            .envs(test_git_environment::isolated_git_config())
            .args([
                "check-command",
                "--",
                "cargo",
                "test",
                "--locked",
                "--offline",
                "--workspace",
                "--no-run",
                "--message-format=json-render-diagnostics",
            ])
            .stdout(output),
    )?;
    if code != 0 {
        return Ok(code);
    }
    mac_parallel::prepare_cleanup()
}

fn mac_cleanup_for(diagnostic: bool) -> Result<i32> {
    let program = path("CI_MAC_WARNING_RUNNER")?;
    let workspace = mac_parallel::source_for(diagnostic)?;
    let mut verify = Command::new(&program);
    let mut test = Command::new(&program);
    let test_cli = workspace.join("target/debug/ai-cockpit");
    let code = status(verify.arg("verify-macos-cleanup-cli"))?;
    if code != 0 {
        return Ok(code);
    }
    status(
        test.envs(test_git_environment::isolated_git_config())
            .env("AI_COCKPIT_TEST_CLI", test_cli)
            .args([
                "check-command",
                "--",
                "cargo",
                "test",
                "--locked",
                "--offline",
                "-p",
                "cockpit-verification",
                "--lib",
                "--",
                "retained_owner_cleanup_tests::independent_cli_requests_cleanup_from_real_owner",
                "--ignored",
                "--exact",
                "--test-threads=1",
            ]),
    )
}

fn hosted_verification() -> Result<i32> {
    let runtime = Path::new("target/release/ai-cockpit");
    let code =
        status(Command::new(runtime).args(["__ci-quality-route", "verify-hosted-observer"]))?;
    if code != 0 {
        return Ok(code);
    }
    status(
        Command::new(runtime)
            .arg("__hosted-runtime-verification")
            .arg(runtime)
            .arg(path("GITHUB_WORKSPACE")?)
            .arg(path("ROUTE_CONTRACT_PATH")?)
            .arg("target"),
    )
}

fn run() -> Result<i32> {
    let mode = env::args().skip(1).collect::<Vec<_>>();
    if mode
        .first()
        .is_some_and(|argument| argument == "release-failure")
    {
        if release_failure::retain_outcomes(&mode[1..]).is_err() {
            eprintln!("Release failure diagnostics unavailable; inspect the job timeline.");
        }
        return Ok(0);
    }

    match mode
        .as_slice()
        .first()
        .map(String::as_str)
        .filter(|_| mode.len() == 1)
    {
        Some("quality-summary") => workflow_summary(quality_summary::Platform::Linux),
        Some("mac-quality-summary") => workflow_summary(quality_summary::Platform::Mac),
        Some("windows-quality-summary") => workflow_summary(quality_summary::Platform::Windows),
        Some("quality-tools") => execute_tools(Tools::Quality),
        Some("windows-aggregate") => execute_tools(Tools::WindowsAggregate),
        Some("windows-check-result") => suite_success().map(|()| 0),
        Some("mac-tools") => execute_tools(Tools::Mac),
        Some("mac-strip") => mac_rust_tools::Tools::resolve().map(|_| 0),
        Some("oracle-tools") => execute_tools(Tools::Oracle),
        Some("disk-telemetry") => {
            disk_telemetry();
            Ok(0)
        }
        Some("mac-temp") => mac_temp().map(|()| 0),
        Some("mac-precompile") => mac_precompile(),
        Some("mac-authority-plan") => mac_parallel::authority(),
        Some("mac-worker-fetch") => mac_parallel::fetch(),
        Some("mac-serial-scanner") => mac_parallel::scanner(),
        Some("mac-run-role") => mac_parallel::role(),
        Some("mac-run-local-roles") => mac_parallel::local_roles(),
        Some("mac-verification-authority") => mac_parallel::verification_authority(),
        Some("mac-verification-scanner") => mac_parallel::verification_scanner(),
        Some("mac-run-verification-role") => mac_parallel::verification_role(),
        Some("mac-run-verification-local-roles") => mac_parallel::verification_local_roles(),
        Some("mac-aggregate") => mac_parallel::aggregate(),
        Some("mac-cleanup") => mac_cleanup_for(false),
        Some("hosted-verification") => hosted_verification(),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unknown native CI workflow operation",
        )
        .into()),
    }
}

fn main() {
    std::process::exit(run().unwrap_or_else(|error| {
        eprintln!("{error}");
        1
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn shell_exit_projection_keeps_normal_codes_and_unix_signals() {
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            for (raw, expected) in [(0, 0), (7 << 8, 7), (15, 143), (9, 137)] {
                assert_eq!(exit_code(ExitStatus::from_raw(raw)), expected);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::ExitStatusExt;
            for expected in [0, 1, 7, 143] {
                assert_eq!(exit_code(ExitStatus::from_raw(expected as u32)), expected);
            }
        }
    }

    #[test]
    fn immutable_tools_require_exact_commit_and_clean_tracked_and_untracked_inputs() {
        let name = format!(
            "cockpit-ci-tools-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let root = Scratch(env::temp_dir().join(name));
        fs::create_dir(&root.0).unwrap();
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .current_dir(&root.0)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{args:?}: {output:?}");
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        let tools = root.0.join("tests/ci/gate-plan-artifact");
        fs::create_dir_all(&tools).unwrap();
        fs::write(root.0.join(".gitignore"), "ignored-build.rs\n").unwrap();
        let input = tools.join("Cargo.toml");
        fs::write(&input, "immutable input\n").unwrap();
        git(&["init", "-q"]);
        git(&["add", "."]);
        git(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "workflow",
        ]);
        let expected = git(&["rev-parse", "HEAD"]);
        fs::write(root.0.join("candidate-source"), "outside trusted paths").unwrap();
        assert!(verify_source(&root.0, &expected).is_ok());
        assert!(
            verify_source(&root.0, &"0".repeat(40))
                .unwrap_err()
                .to_string()
                .contains("GITHUB_WORKFLOW_SHA")
        );
        fs::write(&input, "changed tracked input\n").unwrap();
        assert!(
            verify_source(&root.0, &expected)
                .unwrap_err()
                .to_string()
                .contains("not clean")
        );
        git(&["restore", "tests/ci/gate-plan-artifact/Cargo.toml"]);
        fs::write(tools.join("ignored-build.rs"), "unexpected build input").unwrap();
        assert!(
            verify_source(&root.0, &expected)
                .unwrap_err()
                .to_string()
                .contains("not clean")
        );
        fs::remove_file(tools.join("ignored-build.rs")).unwrap();
        fs::write(tools.join("build.rs"), "unexpected untracked build input").unwrap();
        assert!(
            verify_source(&root.0, &expected)
                .unwrap_err()
                .to_string()
                .contains("not clean")
        );
    }

    #[test]
    fn disk_telemetry_preserves_numeric_available_field_and_unknown_fallback() {
        assert_eq!(available_kib(b"Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/disk 1000 20 980 2% /\n"), Some("980"));
        assert_eq!(available_kib(b"Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/disk 1000 20 ? 2% /\n"), None);
        assert_eq!(available_kib(b""), None);
    }
}
