use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) fn capture_fixture_worker(
    command: &mut Command,
    directory: &Path,
) -> (PathBuf, PathBuf) {
    let stdout = directory.join("cli-fixture-worker.stdout");
    let stderr = directory.join("cli-fixture-worker.stderr");
    command
        .stdout(fs::File::create(&stdout).expect("create paired worker stdout capture"))
        .stderr(fs::File::create(&stderr).expect("create paired worker stderr capture"));
    (stdout, stderr)
}

fn worker_capture_text(path: &Path) -> String {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(16 * 1024)
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    match read() {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(error) => format!("could not read {}: {error}", path.display()),
    }
}

pub(crate) fn fixture_worker_diagnostics(stdout: &Path, stderr: &Path) -> String {
    format!(
        "stdout={:?}; stderr={:?}",
        worker_capture_text(stdout),
        worker_capture_text(stderr)
    )
}
