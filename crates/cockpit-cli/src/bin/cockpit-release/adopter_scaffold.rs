use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context, Result, ensure};
use clap::Args;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    pub(crate) run_root: PathBuf,
    #[arg(long)]
    pub(crate) rustup_home: PathBuf,
    #[arg(long)]
    pub(crate) rustup_toolchain: String,
}

#[derive(Debug, Args)]
pub(crate) struct PrepareNMinusOneFixtureInputs {
    #[arg(long)]
    pub(crate) run_root: PathBuf,
    #[arg(long)]
    pub(crate) rustup_home: PathBuf,
    #[arg(long)]
    pub(crate) rustup_toolchain: String,
    #[arg(long)]
    pub(crate) path: OsString,
    #[arg(long)]
    pub(crate) isolation_bin: PathBuf,
}

struct ScaffoldEnvironment<'a> {
    home: &'a std::path::Path,
    xdg_config: &'a std::path::Path,
    tmp: &'a std::path::Path,
    cargo_home: &'a std::path::Path,
    rustup_home: &'a std::path::Path,
    rustup_toolchain: &'a str,
    path: &'a std::ffi::OsStr,
}

fn isolated_command(program: &str, environment: ScaffoldEnvironment<'_>) -> Command {
    let ScaffoldEnvironment {
        home,
        xdg_config,
        tmp,
        cargo_home,
        rustup_home,
        rustup_toolchain,
        path,
    } = environment;
    let mut command = Command::new(program);
    command
        .env_clear()
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", xdg_config)
        .env("TMPDIR", tmp)
        .env("CARGO_HOME", cargo_home)
        .env("RUSTUP_HOME", rustup_home)
        .env("RUSTUP_TOOLCHAIN", rustup_toolchain)
        .env("PATH", path)
        .env("LANG", "C")
        .env("LC_ALL", "C")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    crate::adopter_platform::isolate_platform(&mut command, home, xdg_config, tmp);
    command
}

fn child_exit_code(command: &mut Command, program: &str) -> i32 {
    match crate::adopter_platform::status(command) {
        Ok(status) => crate::adopter_runtime_command::exit_code(status),
        Err(error) => {
            eprintln!("env: {program}: {error}");
            if error.kind() == std::io::ErrorKind::NotFound {
                127
            } else {
                126
            }
        }
    }
}

fn command_exit_code(code: i32) -> std::process::ExitCode {
    std::process::ExitCode::from(u8::try_from(code).unwrap_or(1))
}

fn scanner_executable(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    let is_executable = metadata.permissions().mode() & 0o111 != 0;
    #[cfg(not(unix))]
    let is_executable = true;
    metadata.is_file() && is_executable
}

pub(crate) fn prepare_n_minus_one_fixture(
    inputs: PrepareNMinusOneFixtureInputs,
) -> Result<std::process::ExitCode> {
    ensure!(
        fs::symlink_metadata(&inputs.run_root)?.is_dir(),
        "adopter run root must be a regular directory"
    );
    let root = crate::adopter_platform::canonical_command_path(&inputs.run_root)?;
    let adopter = root.join("adopter");
    ensure!(
        matches!(fs::symlink_metadata(&adopter), Err(error) if error.kind() == std::io::ErrorKind::NotFound),
        "adopter checkout must not already exist"
    );
    for name in ["home", "xdg", "tmp", "cargo"] {
        ensure!(
            fs::symlink_metadata(root.join(name))?.is_dir(),
            "invalid adopter isolation directory: {name}"
        );
    }
    ensure!(
        inputs.rustup_home.is_dir(),
        "RUSTUP_HOME is not a directory"
    );
    ensure!(
        !inputs.rustup_toolchain.is_empty(),
        "Rust toolchain is missing"
    );
    ensure!(
        scanner_executable(&inputs.isolation_bin),
        "isolation manifest requires the Rust scanner (AI_COCKPIT_ISOLATION_BIN)"
    );

    let home = root.join("home");
    let xdg = root.join("xdg");
    let tmp = root.join("tmp");
    let cargo_home = root.join("cargo");
    let restricted_command = |program| {
        isolated_command(
            program,
            ScaffoldEnvironment {
                home: &home,
                xdg_config: &xdg,
                tmp: &tmp,
                cargo_home: &cargo_home,
                rustup_home: &inputs.rustup_home,
                rustup_toolchain: &inputs.rustup_toolchain,
                path: &inputs.path,
            },
        )
    };

    let mut cargo_new = restricted_command("cargo");
    cargo_new
        .args(["new", "--lib", "--vcs", "none"])
        .arg(&adopter)
        .stdout(Stdio::null());
    let status = child_exit_code(&mut cargo_new, "cargo");
    if status != 0 {
        return Ok(command_exit_code(status));
    }

    let mut generate_lockfile = restricted_command("cargo");
    generate_lockfile
        .args(["generate-lockfile", "--offline", "--manifest-path"])
        .arg(adopter.join("Cargo.toml"));
    let status = child_exit_code(&mut generate_lockfile, "cargo");
    if status != 0 {
        return Ok(command_exit_code(status));
    }

    fs::write(adopter.join(".gitignore"), "target/\n")?;
    fs::write(adopter.join("AGENTS.md"), b"")?;

    for args in [
        &(["init", "-q"] as [&str; 2])[..],
        &[
            "config",
            "--local",
            "user.name",
            "AI Cockpit N-1 Acceptance",
        ],
        &[
            "config",
            "--local",
            "user.email",
            "ai-cockpit-n-minus-one@example.invalid",
        ],
        &["config", "gc.auto", "0"],
        &["config", "maintenance.auto", "false"],
        &["add", "."],
        &["commit", "-qm", "initial adopter"],
    ] {
        let mut git = restricted_command("git");
        git.arg("-C").arg(&adopter).args(args).stdout(Stdio::null());
        let status = child_exit_code(&mut git, "git");
        if status != 0 {
            return Ok(command_exit_code(status));
        }
    }

    for (name, directory) in [
        ("home-before.manifest", home.as_path()),
        ("xdg-before.manifest", xdg.as_path()),
        ("tmp-before.manifest", tmp.as_path()),
        ("cargo-before.manifest", cargo_home.as_path()),
    ] {
        match crate::isolation_fallback::tree_manifest(
            &inputs.isolation_bin,
            directory,
            &root.join(name),
        ) {
            Ok(status) if status == std::process::ExitCode::SUCCESS => {}
            Ok(status) => return Ok(status),
            Err(error) => {
                eprintln!("env: {}: {error}", inputs.isolation_bin.display());
                let code = if error.kind() == std::io::ErrorKind::NotFound {
                    127
                } else {
                    126
                };
                return Ok(command_exit_code(code));
            }
        }
    }
    Ok(std::process::ExitCode::SUCCESS)
}

pub(crate) fn run(inputs: Inputs) -> Result<()> {
    scaffold(inputs, true)
}

pub(crate) fn scaffold(inputs: Inputs, offline: bool) -> Result<()> {
    ensure!(
        fs::symlink_metadata(&inputs.run_root)?.is_dir(),
        "adopter run root must be a regular directory"
    );
    let root = crate::adopter_platform::canonical_command_path(&inputs.run_root)?;
    let adopter = root.join("adopter");
    ensure!(
        matches!(fs::symlink_metadata(&adopter), Err(error) if error.kind() == std::io::ErrorKind::NotFound),
        "adopter checkout must not already exist"
    );
    for name in ["home", "xdg-config", "tmp", "cargo-home"] {
        ensure!(
            fs::symlink_metadata(root.join(name))?.is_dir(),
            "invalid adopter isolation directory: {name}"
        );
    }
    ensure!(
        inputs.rustup_home.is_dir(),
        "RUSTUP_HOME is not a directory"
    );
    ensure!(
        !inputs.rustup_toolchain.is_empty(),
        "Rust toolchain is missing"
    );
    let path = env::var_os("PATH").context("PATH is unavailable for adopter scaffolding")?;
    let home = root.join("home");
    let xdg = root.join("xdg-config");
    let tmp = root.join("tmp");
    let cargo_home = root.join("cargo-home");
    let command = |program: &str| {
        let mut command = isolated_command(
            program,
            ScaffoldEnvironment {
                home: &home,
                xdg_config: &xdg,
                tmp: &tmp,
                cargo_home: &cargo_home,
                rustup_home: &inputs.rustup_home,
                rustup_toolchain: &inputs.rustup_toolchain,
                path: &path,
            },
        );
        command.stdout(Stdio::null());
        command
    };
    let status = crate::adopter_platform::status(
        command("cargo")
            .args(["new", "--lib", "--vcs", "none"])
            .arg(&adopter),
    )
    .context("create isolated adopter project")?;
    ensure!(status.success(), "cargo new failed ({status})");
    fs::write(adopter.join(".gitignore"), "target/\n")?;
    let mut generate_lockfile = command("cargo");
    generate_lockfile.arg("generate-lockfile");
    if offline {
        generate_lockfile.arg("--offline");
    }
    let status = crate::adopter_platform::status(
        generate_lockfile
            .arg("--manifest-path")
            .arg(adopter.join("Cargo.toml")),
    )
    .context("generate isolated adopter lockfile")?;
    ensure!(
        status.success(),
        "cargo generate-lockfile failed ({status})"
    );

    for args in [
        &["init", "-q"][..],
        &["config", "user.name", "AI Cockpit Release Acceptance"],
        &[
            "config",
            "user.email",
            "ai-cockpit-release-acceptance@example.invalid",
        ],
        &["config", "gc.auto", "0"],
        &["config", "maintenance.auto", "false"],
        &["add", "."],
        &["commit", "-qm", "initial adopter scaffold"],
    ] {
        let status =
            crate::adopter_platform::status(command("git").current_dir(&adopter).args(args))
                .with_context(|| format!("run adopter git {}", args[0]))?;
        ensure!(
            status.success(),
            "adopter git {} failed ({status})",
            args[0]
        );
    }
    Ok(())
}
