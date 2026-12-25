use anyhow::{Context, Result, ensure};
use std::{fs, path::Path, process::Command, time::Duration};

const SOURCE: &str = "COCKPIT_FIXTURE_EXECUTABLE_COPY_SOURCE";
const DESTINATION: &str = "COCKPIT_FIXTURE_EXECUTABLE_COPY_DESTINATION";
const COMPLETE: &str = "COCKPIT_FIXTURE_EXECUTABLE_COPY_COMPLETE";

pub(crate) fn copy_child_from_environment() -> Result<()> {
    let source = std::env::var_os(SOURCE).context("fixture copy source")?;
    let destination = std::env::var_os(DESTINATION).context("fixture copy destination")?;
    fs::copy(source, destination).context("copy fixture executable in isolated process")?;
    println!("\n{COMPLETE}");
    Ok(())
}

#[test]
#[ignore = "subprocess fixture"]
fn copy_child() {
    copy_child_from_environment().expect("isolated executable copy");
}

pub(crate) fn copy(
    source: impl AsRef<Path>,
    destination: impl AsRef<Path>,
    timeout: Duration,
) -> Result<()> {
    let module = module_path!()
        .split_once("::")
        .context("fixture copy module path")?
        .1;
    let test = format!("{module}::copy_child");
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args([
            "--exact",
            &test,
            "--ignored",
            "--test-threads=1",
            "--nocapture",
        ])
        .env(SOURCE, source.as_ref())
        .env(DESTINATION, destination.as_ref());
    let output = cockpit_agent::run_bounded_probe(command, timeout, 4096, 4096)
        .context("isolated fixture copy child")?;
    ensure!(
        output.status.success()
            && String::from_utf8_lossy(&output.stdout)
                .lines()
                .any(|line| line == COMPLETE),
        "isolated fixture copy did not complete: status={:?}, stdout={}, stderr={}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}
