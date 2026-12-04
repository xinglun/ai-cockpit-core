use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    env,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Selection {
    selection_method: String,
    work_item_id: Option<String>,
    base_revision: Option<String>,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let workspace =
        PathBuf::from(env::var_os("GITHUB_WORKSPACE").context("GITHUB_WORKSPACE missing")?);
    match env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => select(&workspace),
        [operation] if operation == "build-selector" => build_selector(&workspace),
        _ => anyhow::bail!("CI route selector requires no argument or build-selector"),
    }
}

fn build_selector(workspace: &Path) -> Result<()> {
    let source = workspace.join("target/route-selector-source");
    let revision = Command::new("git")
        .current_dir(&source)
        .args(["rev-parse", "HEAD"])
        .output()?;
    ensure!(
        revision.status.success()
            && String::from_utf8(revision.stdout)?.trim() == env::var("EXPECTED_SELECTOR_SHA")?,
        "trusted selector source revision mismatch"
    );
    let temporary = PathBuf::from(env::var_os("RUNNER_TEMP").context("RUNNER_TEMP missing")?);
    let build = tempfile::Builder::new()
        .prefix("route-selector-build.")
        .tempdir_in(temporary)?;
    let status = Command::new("cargo")
        .args(["build", "--locked", "--manifest-path"])
        .arg(source.join("Cargo.toml"))
        .args(["--package", "cockpit-cli", "--bin", "ai-cockpit"])
        .env("CARGO_TARGET_DIR", build.path())
        .status()?;
    ensure!(
        status.success(),
        "trusted route selector build failed: {status}"
    );
    let runtime = build
        .path()
        .join("debug")
        .join(format!("ai-cockpit{}", env::consts::EXE_SUFFIX));
    let sha256 = selector_digest(&runtime)?;
    let status = Command::new(&runtime)
        .args(["__resolve-work-item", "--help"])
        .stdout(Stdio::null())
        .status()?;
    ensure!(
        status.success(),
        "trusted selector source does not provide __resolve-work-item"
    );
    let controller = env::current_exe()?;
    let runtime = runtime
        .to_str()
        .context("trusted selector executable path is not UTF-8")?;
    let controller = controller
        .to_str()
        .context("trusted route controller path is not UTF-8")?;
    ensure!(
        !runtime.contains(['\n', '\r']) && !controller.contains(['\n', '\r']),
        "CI selector paths must be single lines"
    );
    let mut outputs = github_output()?;
    writeln!(
        outputs,
        "sha256={sha256}\nbinary={runtime}\ncontroller={controller}"
    )?;
    let _retained_build = build.keep();
    Ok(())
}

fn select(workspace: &Path) -> Result<()> {
    let event = env::var("EVENT_NAME")?;
    let (head, base, pr) = match event.as_str() {
        "pull_request" => (
            commit(workspace, &env::var("PR_HEAD_SHA")?)?,
            Some(commit(workspace, &env::var("PR_BASE_SHA")?)?),
            Some((
                env::var_os("PR_HEAD_REF").context("PR_HEAD_REF missing")?,
                env::var_os("PR_URL").context("PR_URL missing")?,
            )),
        ),
        "push" => (commit(workspace, &env::var("GITHUB_SHA")?)?, None, None),
        _ => anyhow::bail!("unsupported CI route selector event"),
    };
    let runtime = PathBuf::from(env::var_os("ROUTE_SELECTOR").context("ROUTE_SELECTOR missing")?);
    verify_selector(&runtime, &env::var("ROUTE_RUNTIME_SHA256")?)?;
    let selection_path = workspace.join("target/quality-selection.json");
    let mut command = Command::new(&runtime);
    command
        .current_dir(workspace)
        .args(["__resolve-work-item", "--repo"])
        .arg(workspace)
        .args(["--event", &event, "--head", &head, "--output"])
        .arg(&selection_path);
    if let Some((reference, url)) = pr {
        command.args([
            OsString::from("--pr-head-ref"),
            reference,
            OsString::from("--pr-url"),
            url,
        ]);
    }
    let status = command.status()?;
    ensure!(status.success(), "trusted route selector failed: {status}");
    ensure!(
        fs::symlink_metadata(&selection_path)
            .is_ok_and(|metadata| metadata.is_file() && metadata.len() <= 1024 * 1024),
        "expected a regular bounded route selection receipt"
    );
    let selection: Selection = serde_json::from_slice(&fs::read(selection_path)?)?;
    let fields = [
        ("selection_method", selection.selection_method),
        ("work_item_id", selection.work_item_id.unwrap_or_default()),
        (
            "base_revision",
            base.or(selection.base_revision).unwrap_or_default(),
        ),
        ("head_revision", head),
    ];
    ensure!(
        fields
            .iter()
            .all(|(_, value)| !value.contains(['\r', '\n'])),
        "route selector output is not a single line"
    );
    let mut output = github_output()?;
    for (name, value) in fields {
        writeln!(output, "{name}={value}")?;
    }
    Ok(())
}

fn commit(repo: &Path, value: &str) -> Result<String> {
    ensure!(
        matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "CI route selection requires a full commit ID"
    );
    let output = Command::new("git")
        .current_dir(repo)
        .args(["rev-parse", "--verify", "--end-of-options"])
        .arg(format!("{value}^{{commit}}"))
        .output()?;
    ensure!(
        output.status.success(),
        "CI route commit lookup failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn github_output() -> Result<File> {
    let output = env::var_os("GITHUB_OUTPUT").context("GITHUB_OUTPUT missing")?;
    OpenOptions::new()
        .append(true)
        .open(output)
        .context("open GITHUB_OUTPUT")
}

fn verify_selector(path: &Path, expected: &str) -> Result<()> {
    ensure!(
        selector_digest(path)? == expected,
        "trusted route selector digest does not match its build"
    );
    Ok(())
}

fn selector_digest(path: &Path) -> Result<String> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        path.is_absolute() && metadata.is_file(),
        "trusted route selector must be a regular absolute file"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            metadata.permissions().mode() & 0o111 != 0,
            "trusted route selector must be executable"
        );
    }
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path)?, &mut hash)?;
    Ok(hex::encode(hash.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selector_digest_binds_the_existing_executable() {
        let binary = env::current_exe().unwrap();
        let mut digest = Sha256::new();
        io::copy(&mut File::open(&binary).unwrap(), &mut digest).unwrap();
        verify_selector(&binary, &hex::encode(digest.finalize())).unwrap();
        assert!(verify_selector(&binary, &"0".repeat(64)).is_err());
    }
}
