use cockpit_release::isolation_source::SourceCheckout;
use serde::Deserialize;
use std::{
    fs,
    io::{self, Write},
    path::{Component, Path},
    process::{Command, ExitCode, ExitStatus},
};

pub(crate) fn status_code(status: ExitStatus) -> u8 {
    u8::try_from(crate::adopter_runtime_command::exit_code(status)).unwrap_or(1)
}

pub(crate) fn tree_manifest(scanner: &Path, root: &Path, output: &Path) -> io::Result<ExitCode> {
    Ok(ExitCode::from(status_code(
        crate::adopter_platform::status(&mut tree_manifest_command(scanner, root, output))?,
    )))
}

pub(crate) fn tree_manifest_command(scanner: &Path, root: &Path, output: &Path) -> Command {
    let mut command = Command::new(scanner);
    command
        .args(["isolation-manifest", "--root"])
        .arg(root)
        .arg("--output")
        .arg(output);
    command
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContainmentRecord {
    path: String,
    #[serde(rename = "type")]
    entry_type: String,
    target: Option<String>,
    resolved_target: Option<String>,
}

fn legacy_containment(root: &Path, manifest: &Path) -> anyhow::Result<()> {
    let root = crate::adopter_platform::canonical_command_path(root)?;
    let input = fs::read_to_string(manifest)?;
    for line in input.lines() {
        let record: ContainmentRecord = serde_json::from_str(line)?;
        if record.entry_type != "symlink" {
            continue;
        }
        let target = record.target.as_deref().unwrap_or_default();
        let Some(resolved) = record
            .resolved_target
            .as_deref()
            .filter(|value| !value.is_empty())
        else {
            anyhow::bail!("symlink target is unresolved: {} -> {target}", record.path);
        };
        let path = Path::new(resolved);
        if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
            anyhow::bail!(
                "symlink target escapes allowed root: {} -> {resolved}",
                record.path
            );
        }
        #[cfg(windows)]
        let native_path;
        #[cfg(windows)]
        let path = if crate::adopter_platform::native_windows_acceptance() {
            native_path = crate::adopter_platform::canonical_command_path(path)?;
            native_path.as_path()
        } else {
            path
        };
        if !path.starts_with(&root) {
            anyhow::bail!(
                "symlink target escapes allowed root: {} -> {resolved}",
                record.path
            );
        }
    }
    Ok(())
}

fn legacy_source(
    scanner: &Path,
    root: &Path,
    source_output: &Path,
    output: &Path,
) -> anyhow::Result<u8> {
    let inventory = SourceCheckout::new(root, source_output)?;
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut path_list = tempfile::NamedTempFile::new_in(parent)?;
    let checked_root = crate::adopter_platform::canonical_command_path(inventory.root())?;
    let mut paths = inventory.paths_with(|command| {
        crate::adopter_platform::output(command.current_dir(&checked_root))
    })?;
    paths.sort_unstable();
    paths.dedup();
    for path in paths {
        let path = path
            .to_str()
            .ok_or_else(|| io::Error::other("source manifest path list contains non-UTF-8 path"))?;
        path_list.write_all(path.as_bytes())?;
        path_list.write_all(b"\0")?;
    }
    path_list.flush()?;
    let mut native = Command::new(scanner);
    native
        .args(["isolation-manifest", "--root"])
        .arg(&checked_root)
        .arg("--paths-file")
        .arg(path_list.path())
        .arg("--output")
        .arg(output);
    if let Some(excluded) = inventory.excluded() {
        native.arg("--mask-ancestors-of").arg(excluded);
    }
    Ok(status_code(crate::adopter_platform::status(&mut native)?))
}

pub fn run(
    root: &Path,
    scanner: &Path,
    source_checkout_output: Option<&Path>,
    output: Option<&Path>,
    containment: Option<&Path>,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    run_code(root, scanner, source_checkout_output, output, containment).map(ExitCode::from)
}

pub(crate) fn run_code(
    root: &Path,
    scanner: &Path,
    source_checkout_output: Option<&Path>,
    output: Option<&Path>,
    containment: Option<&Path>,
) -> Result<u8, Box<dyn std::error::Error>> {
    let help = crate::adopter_platform::output(
        Command::new(scanner).args(["isolation-manifest", "--help"]),
    )?;
    let help_text = String::from_utf8_lossy(&help.stdout);
    let mut native = Command::new(scanner);
    native.args(["isolation-manifest", "--root"]).arg(root);
    match (source_checkout_output, output, containment) {
        (Some(source_output), Some(output), None) => {
            if help.status.success() && help_text.contains("--source-checkout-output") {
                return Ok(status_code(crate::adopter_platform::status(
                    native
                        .arg("--source-checkout-output")
                        .arg(source_output)
                        .arg("--output")
                        .arg(output),
                )?));
            }
            return Ok(legacy_source(scanner, root, source_output, output)?);
        }
        (None, None, Some(manifest)) => {
            if !help.status.success() {
                io::stderr().lock().write_all(&help.stderr)?;
                return Ok(status_code(help.status));
            }
            if help_text.contains("--check-containment-of") {
                return Ok(status_code(crate::adopter_platform::status(
                    native.arg("--check-containment-of").arg(manifest),
                )?));
            }
            legacy_containment(root, manifest)?;
        }
        _ => {
            return Err(
                "isolation manifest requires source checkout output or containment mode".into(),
            );
        }
    }
    Ok(0)
}
