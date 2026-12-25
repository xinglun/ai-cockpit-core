use anyhow::{Context, Result, bail, ensure};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Instant,
};

fn role_command(
    executable: &Path,
    root: &Path,
    scratch: &Path,
    role: &str,
    operation: &str,
) -> Result<Command> {
    let role_root = scratch.join(format!("public-pair-{role}"));
    fs::create_dir(&role_root)?;
    let output = role_root.join("github-output");
    fs::File::create_new(&output)?;
    let mut command = Command::new(executable);
    command
        .current_dir(root)
        .env("TMPDIR", &role_root)
        .env("GITHUB_OUTPUT", output)
        .arg(operation);
    Ok(command)
}

fn run(role: &str, mut command: Command) -> bool {
    let clock = Instant::now();
    let result = command.status();
    eprintln!(
        "public release role={role} elapsed_ms={} outcome={result:?}",
        clock.elapsed().as_millis()
    );
    result.is_ok_and(|status| status.success())
}

fn readiness(name: &str) -> Result<bool> {
    match env::var(name)?.as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => bail!("invalid public readiness value for {name}"),
    }
}

pub(super) fn launch(root: &Path) -> Result<i32> {
    let install_required = match env::var("RELEASE_PLAN_MODE")?.as_str() {
        "normal_release"
        | "source_only_release"
        | "historical_tag_recovery"
        | "post_release_acceptance" => true,
        "independent_public_acceptance" => false,
        _ => bail!("public release pair is not admitted for the selected mode"),
    };
    let install_ready = readiness("PUBLIC_INSTALL_READY")?;
    let upgrade_ready = readiness("PUBLIC_UPGRADE_READY")?;
    let previous = env::var("FROM_TAG")?;
    let upgrade_operation = if previous.is_empty() {
        "record-public-no-predecessor"
    } else {
        "public-upgrade"
    };
    ensure!(
        install_required || !upgrade_ready || !previous.is_empty(),
        "independent public acceptance requires an upgrade predecessor"
    );
    let root = root.canonicalize()?;
    super::verify(&root, "x86_64-unknown-linux-gnu")?;
    let runner = PathBuf::from(env::var_os("RUNNER_TEMP").context("RUNNER_TEMP missing")?);
    let output = PathBuf::from(env::var_os("GITHUB_OUTPUT").context("GITHUB_OUTPUT missing")?);
    ensure!(
        fs::symlink_metadata(&output)?.is_file(),
        "invalid public scheduler output"
    );
    let executable = env::current_exe()?;
    let mut install = (install_required && install_ready)
        .then(|| role_command(&executable, &root, &runner, "install", "public-install"))
        .transpose()?;
    if let Some(command) = &mut install {
        command.env_remove("FROM_TAG").env_remove("TO_TAG");
    }
    let upgrade = upgrade_ready
        .then(|| role_command(&executable, &root, &runner, "upgrade", upgrade_operation))
        .transpose()?;
    let (install, upgrade) = thread::scope(|scope| {
        let install = install.map(|command| scope.spawn(move || run("install", command)));
        let upgrade = upgrade.map(|command| scope.spawn(move || run("upgrade", command)));
        (
            install_required.then(|| install.is_some_and(|task| task.join().unwrap_or(false))),
            upgrade.is_some_and(|task| task.join().unwrap_or(false)),
        )
    });
    let install_state = match install {
        Some(true) => "success",
        Some(false) => "failure",
        None => "skipped",
    };
    let upgrade_state = if upgrade { "success" } else { "failure" };
    let mut output = fs::OpenOptions::new().append(true).open(output)?;
    writeln!(output, "install={install_state}\nupgrade={upgrade_state}")?;
    Ok(i32::from(install == Some(false) || !upgrade))
}
