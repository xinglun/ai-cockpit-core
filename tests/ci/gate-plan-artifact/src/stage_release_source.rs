use anyhow::{Context, Result, ensure};
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, File, OpenOptions},
};
use sha2::{Digest, Sha256};
use std::{
    env,
    ffi::OsStr,
    io::{self, Read, Seek, Write},
    path::Path,
    process::Command,
};

const ROUTE: &str = "release-quality-route.json";
const RUNTIME: &str = "ai-cockpit";
const SHADOW: &str = "cockpit-runtime-shadow-policy";
const OBSERVER: &str = "cockpit-process-observer-test-runner";
const FAILURE_RECEIPT: &str = "release-source-quality-failure.json";
#[path = "release_source_failure_diagnostics.rs"]
mod release_source_failure_diagnostics;

fn main() {
    if let Err(error) = run() {
        eprintln!("stage release source: {error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let [operation] = arguments.as_slice() else {
        anyhow::bail!("expected seal-tools, prepare, stage-tools or record-source-quality-failure");
    };
    if operation == "seal-tools" {
        return seal_tools(&env::current_dir()?.canonicalize()?);
    }
    let workspace = env::var_os("GITHUB_WORKSPACE").context("release workspace missing")?;
    let root = Path::new(&workspace).canonicalize()?;
    if operation == "record-source-quality-failure" {
        return record_source_quality_failure(&root);
    }
    let expected = env::var("EXPECTED_SOURCE").context("selected release revision missing")?;
    stage(&root, &expected, operation)
}

fn record_source_quality_failure(root: &Path) -> Result<()> {
    let workspace = Dir::open_ambient_dir(root, ambient_authority())?;
    let output = directory(&directory(&workspace, "release-source")?, "target")?;
    let mut receipt = serde_json::to_vec(&release_source_failure_diagnostics::observe(
        &workspace, &output,
    ))?;
    receipt.push(b'\n');
    store_failure_receipt(&output, &receipt)
}

fn store_failure_receipt(output: &Dir, receipt: &[u8]) -> Result<()> {
    let check_existing = || {
        ensure!(
            release_source_failure_diagnostics::bounded(
                output,
                FAILURE_RECEIPT,
                receipt.len() as u64,
            )
            .as_deref()
                == Some(receipt),
            "source quality failure receipt conflicts with existing evidence"
        );
        Ok(())
    };
    match output.symlink_metadata(FAILURE_RECEIPT) {
        Ok(_) => return check_existing(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let temporary = format!(".{FAILURE_RECEIPT}.{}.pending", std::process::id());
    let mut file = output.open_with(&temporary, OpenOptions::new().write(true).create_new(true))?;
    let staged = (|| {
        file.write_all(receipt)?;
        file.sync_all()?;
        output.hard_link(&temporary, output, FAILURE_RECEIPT)
    })();
    drop(file);
    let cleaned = output.remove_file(&temporary);
    match staged {
        Ok(()) => Ok(cleaned?),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            cleaned?;
            check_existing()
        }
        Err(error) => Err(error.into()),
    }
}

fn stage(root: &Path, expected: &str, operation: &OsStr) -> Result<()> {
    let workspace = Dir::open_ambient_dir(root, ambient_authority())?;
    let source = workspace
        .open_dir_nofollow("release-source")
        .context("open selected release checkout")?;
    let result = Command::new("git")
        .current_dir(root.join("release-source"))
        .args(["--no-replace-objects", "rev-parse", "HEAD"])
        .output()
        .context("read selected release source revision")?;
    ensure!(
        lower_hex(expected, 40)
            && result.status.success()
            && result.stdout.strip_suffix(b"\n") == Some(expected.as_bytes()),
        "selected release checkout does not match the resolved source revision"
    );
    let download = workspace
        .open_dir_nofollow("target")
        .context("open release preflight receipt directory")?;
    let tools = download
        .open_dir_nofollow("release")
        .context("open downloaded release tools")?;
    match operation.to_str() {
        Some("prepare") => {
            let runtime = verified_tool(&tools, RUNTIME)?;
            let route = regular(&download, ROUTE)?;
            publish(&mut &route, &directory(&source, "target")?, ROUTE, false)?;
            executable(&runtime)?;
        }
        Some("stage-tools") => {
            let mut runtime = verified_tool(&tools, RUNTIME)?;
            let shadow = verified_tool(&tools, SHADOW)?;
            let mut observer = verified_tool(&tools, OBSERVER)?;
            let output = directory(&directory(&source, "target")?, "release")?;
            publish(&mut runtime, &output, RUNTIME, true)?;
            publish(&mut observer, &output, OBSERVER, true)?;
            executable(&shadow)?;
        }
        _ => anyhow::bail!("expected seal-tools, prepare or stage-tools"),
    }
    Ok(())
}

fn lower_hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn regular(directory: &Dir, name: &str) -> Result<File> {
    let file = directory
        .open_with(
            name,
            OpenOptions::new().read(true).follow(FollowSymlinks::No),
        )
        .with_context(|| format!("open release preflight file {name}"))?;
    ensure!(file.metadata()?.is_file(), "{name} is not a regular file");
    Ok(file)
}

fn verified_tool(directory: &Dir, name: &str) -> Result<File> {
    let sidecar = format!("{name}.sha256");
    let mut expected = String::new();
    regular(directory, &sidecar)?
        .take(66)
        .read_to_string(&mut expected)
        .with_context(|| format!("read {sidecar}"))?;
    let expected = expected.strip_suffix('\n').unwrap_or(&expected);
    ensure!(lower_hex(expected, 64), "invalid {sidecar}");
    let mut binary = regular(directory, name)?;
    ensure!(
        digest_tool(&mut binary, name)? == expected,
        "{name} SHA-256 does not match the release preflight build"
    );
    binary.rewind()?;
    Ok(binary)
}

fn digest_tool(binary: &mut File, name: &str) -> Result<String> {
    let mut digest = Sha256::new();
    io::copy(binary, &mut digest).with_context(|| format!("hash {name}"))?;
    Ok(hex::encode(digest.finalize()))
}

fn seal_tools(root: &Path) -> Result<()> {
    let workspace = Dir::open_ambient_dir(root, ambient_authority())?;
    let tools = workspace
        .open_dir_nofollow("target")?
        .open_dir_nofollow("release")?;
    let mut sidecars = Vec::new();
    for name in [RUNTIME, SHADOW, OBSERVER] {
        let mut tool = regular(&tools, name)?;
        #[cfg(unix)]
        {
            use cap_std::fs::PermissionsExt;
            ensure!(
                tool.metadata()?.permissions().mode() & 0o111 != 0,
                "{name} is not executable"
            );
        }
        sidecars.push((
            format!("{name}.sha256"),
            format!("{}\n", digest_tool(&mut tool, name)?),
        ));
    }
    for (name, digest) in sidecars {
        publish(&mut digest.as_bytes(), &tools, &name, false)?;
    }
    Ok(())
}

fn directory(parent: &Dir, name: &str) -> Result<Dir> {
    match parent.create_dir(name) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error).with_context(|| format!("create {name}")),
    }
    parent
        .open_dir_nofollow(name)
        .with_context(|| format!("open release staging directory {name}"))
}

fn publish(
    input: &mut impl Read,
    directory: &Dir,
    name: &str,
    executable_file: bool,
) -> Result<()> {
    let mut output = directory
        .open_with(name, OpenOptions::new().write(true).create_new(true))
        .with_context(|| format!("create source-local release file {name}"))?;
    io::copy(input, &mut output)
        .with_context(|| format!("copy source-local release file {name}"))?;
    if executable_file {
        executable(&output)?;
    }
    Ok(())
}

fn executable(file: &File) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        file.set_permissions(cap_std::fs::Permissions::from_std(
            std::fs::Permissions::from_mode(0o755),
        ))?;
    }
    #[cfg(not(unix))]
    let _ = file;
    Ok(())
}
