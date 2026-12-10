use std::{
    fs, io,
    os::windows::fs::MetadataExt,
    path::{Component, Path, PathBuf, Prefix},
    process::{Command, ExitCode, Stdio},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand};
use serde::Serialize;
use serde_json::json;

const RUN_PREFIX: &str = "ai-cockpit-adopter-acceptance.";
const REPARSE_POINT: u32 = 0x400;

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    cygpath: PathBuf,
    #[arg(long)]
    stat: PathBuf,
    #[arg(long)]
    remove: PathBuf,
    #[arg(long)]
    source: String,
    #[arg(long)]
    output: String,
    #[command(subcommand)]
    command: Operation,
}

#[derive(Debug, Subcommand)]
enum Operation {
    Current {
        #[arg(long)]
        root: String,
        #[arg(long)]
        parent: String,
        #[arg(long)]
        device_inode: String,
    },
}

struct Target {
    path: String,
    parent: String,
    basename: String,
    device_inode: String,
}

struct Tools<'a> {
    cygpath: &'a Path,
    stat: &'a Path,
    remove: &'a Path,
}

#[derive(Default, Serialize)]
struct CurrentReport {
    validated: bool,
    removed: bool,
    reason: String,
}

struct CheckedRoot {
    physical: PathBuf,
    posix: String,
    native_identity: [u64; 2],
}

pub(crate) fn run(inputs: Inputs) -> Result<ExitCode> {
    let Operation::Current {
        root,
        parent,
        device_inode,
    } = inputs.command;
    if network_path(&inputs.source) || network_path(&inputs.output) {
        return legacy();
    }
    let cygpath = local_tool(&inputs.cygpath, "cygpath")?;
    let stat = local_tool(&inputs.stat, "stat")?;
    let remove = local_tool(&inputs.remove, "rm")?;
    ensure!(
        cygpath.parent() == stat.parent() && cygpath.parent() == remove.parent(),
        "Windows cleanup tools do not belong to the same POSIX installation"
    );
    let tools = Tools {
        cygpath: &cygpath,
        stat: &stat,
        remove: &remove,
    };
    let protected = [
        tools.resolve(&inputs.source)?.canonicalize()?,
        tools.resolve(&inputs.output)?.canonicalize()?,
    ];
    if network_path(&root) || network_path(&parent) {
        return legacy();
    }
    let mut report = CurrentReport::default();
    let state = (|| {
        let input = tools.resolve(&root)?;
        let parent_path = tools.resolve(&parent)?;
        ensure!(parent_path.is_dir(), "run_root parent directory is missing");
        if absent(&input)? {
            report.validated = true;
            report.removed = true;
            report.reason = "run_root was already absent".into();
            return Ok(());
        }
        let basename = input
            .file_name()
            .and_then(|name| name.to_str())
            .context("run_root basename did not match the acceptance temp boundary")?
            .to_owned();
        let target = Target {
            path: root,
            parent,
            basename,
            device_inode,
        };
        let checked = tools.validate(&target, &protected)?;
        report.validated = true;
        tools.delete(&target, checked)?;
        report.removed = true;
        report.reason = "validated run_root removed".into();
        Ok::<(), anyhow::Error>(())
    })();
    if let Err(error) = &state {
        report.reason = if report.validated {
            "validated run_root removal failed".into()
        } else {
            error.to_string()
        };
        eprintln!("{error:#}");
    }
    println!("{}", serde_json::to_string(&report)?);
    Ok(if state.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

impl Tools<'_> {
    fn resolve(&self, path: &str) -> Result<PathBuf> {
        let supplied = Path::new(path);
        if local_absolute(supplied) {
            return Ok(supplied.to_path_buf());
        }
        ensure!(
            path.starts_with('/') && !path.starts_with("//"),
            "Windows cleanup path is not an absolute local path"
        );
        let converted = self.convert("-wa", supplied)?;
        let converted = PathBuf::from(converted);
        ensure!(
            local_absolute(&converted),
            "Windows cleanup conversion did not produce an absolute local path"
        );
        Ok(converted)
    }

    fn convert(&self, mode: &str, argument: &Path) -> Result<String> {
        let output = Command::new(self.cygpath)
            .arg(mode)
            .arg("--")
            .arg(argument)
            .output()?;
        ensure!(
            output.status.success(),
            "Windows cleanup path conversion failed"
        );
        parse_line(&output.stdout)
    }

    fn read_device_inode(&self, posix: &str) -> Result<String> {
        let output = Command::new(self.stat)
            .args(["-c", "%d\t%i", "--", posix])
            .output()?;
        ensure!(
            output.status.success(),
            "Windows cleanup device/inode observation failed"
        );
        let line = parse_line(&output.stdout)?;
        ensure!(
            valid_device_inode(&line),
            "Windows cleanup device/inode observation is malformed"
        );
        Ok(line)
    }

    fn validate(&self, target: &Target, protected: &[PathBuf; 2]) -> Result<CheckedRoot> {
        ensure!(
            valid_device_inode(&target.device_inode),
            "run_root device/inode identity changed"
        );
        let root = self.resolve(&target.path)?;
        let parent_input = self.resolve(&target.parent)?;
        let parent = parent_input.canonicalize()?;
        ensure!(
            self.convert("-ua", &parent_input)? != "/",
            "run_root safety boundary rejected the path"
        );
        let initial = directory_identity(&root)?;
        let physical = root.canonicalize()?;
        ensure!(
            local_absolute(&physical) && local_absolute(&parent),
            "run_root safety boundary rejected the path"
        );
        ensure!(
            physical.parent() == Some(parent.as_path()),
            "run_root name or parent did not match the acceptance temp boundary"
        );
        ensure!(
            target.basename.starts_with(RUN_PREFIX)
                && physical.file_name().and_then(|name| name.to_str())
                    == Some(target.basename.as_str()),
            "run_root basename did not match the acceptance temp boundary"
        );
        ensure!(
            protected.iter().all(|path| !path.starts_with(&physical)),
            "run_root overlaps the source or the acceptance output"
        );
        let posix = self.convert("-ua", &root)?;
        ensure!(
            posix.starts_with('/') && !posix.starts_with("//"),
            "Windows cleanup conversion did not produce a local POSIX path"
        );
        let reopened = self.resolve(&posix)?;
        ensure!(
            reopened.canonicalize()? == physical && directory_identity(&reopened)? == initial,
            "run_root changed during Windows path conversion"
        );
        ensure!(
            self.read_device_inode(&posix)? == target.device_inode
                && directory_identity(&root)? == initial,
            "run_root device/inode identity changed"
        );
        Ok(CheckedRoot {
            physical,
            posix,
            native_identity: initial,
        })
    }

    fn delete(&self, target: &Target, checked: CheckedRoot) -> Result<()> {
        for attempt in 1..=5 {
            if absent(&checked.physical)? {
                ensure!(attempt == 1, "validated run_root removal failed");
                return Ok(());
            }
            let resolved = self.resolve(&checked.posix)?;
            ensure!(
                resolved.canonicalize()? == checked.physical,
                "run_root changed during Windows path conversion"
            );
            ensure!(
                directory_identity(&checked.physical)? == checked.native_identity
                    && self.read_device_inode(&checked.posix)? == target.device_inode
                    && directory_identity(&resolved)? == checked.native_identity,
                "run_root device/inode identity changed"
            );
            let status = Command::new(self.remove)
                .args(["-rf", "--", &checked.posix])
                .stdout(Stdio::null())
                .status()?;
            if status.success() && absent(&checked.physical)? {
                return Ok(());
            }
            if attempt < 5 {
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        anyhow::bail!("validated run_root removal failed")
    }
}

fn legacy() -> Result<ExitCode> {
    println!("{}", json!({"state":"legacy"}));
    Ok(ExitCode::from(2))
}

fn network_path(path: &str) -> bool {
    path.starts_with("//")
        || matches!(Path::new(path).components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..)))
}

fn directory_identity(path: &Path) -> Result<[u64; 2]> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_dir() && metadata.file_attributes() & REPARSE_POINT == 0,
        "run_root is not the original regular directory"
    );
    cockpit_repository::read_pinned_directory_identity(path)
        .map_err(|error| anyhow::anyhow!("read Windows directory identity: {error}"))
}

fn local_absolute(path: &Path) -> bool {
    path.is_absolute()
        && matches!(path.components().next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        && path
            .components()
            .all(|component| !matches!(component, Component::ParentDir))
}

fn local_tool(path: &Path, stem: &str) -> Result<PathBuf> {
    ensure!(
        local_absolute(path),
        "Windows cleanup tool is not a regular local executable: {}",
        path.display()
    );
    let basename = path
        .file_name()
        .and_then(|name| name.to_str())
        .context("missing Windows cleanup tool name")?;
    let executable = format!("{stem}.exe");
    let path = if basename.eq_ignore_ascii_case(stem) {
        path.with_extension("exe")
    } else {
        ensure!(
            basename.eq_ignore_ascii_case(&executable),
            "unexpected Windows cleanup executable: {basename}"
        );
        path.to_path_buf()
    };
    ensure!(
        regular(&path)?,
        "Windows cleanup tool is not a regular local executable: {}",
        path.display()
    );
    Ok(path.canonicalize()?)
}

fn regular(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(meta.is_file() && meta.file_attributes() & REPARSE_POINT == 0),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn absent(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error),
    }
}

fn parse_line(bytes: &[u8]) -> Result<String> {
    let line = std::str::from_utf8(bytes)?;
    let line = line
        .strip_suffix("\r\n")
        .or_else(|| line.strip_suffix('\n'))
        .unwrap_or(line);
    ensure!(
        !line.is_empty() && !line.contains(['\r', '\n', '\0']),
        "Windows cleanup tool did not return a single value"
    );
    Ok(line.to_owned())
}

pub(crate) fn valid_device_inode(value: &str) -> bool {
    value.split_once('\t').is_some_and(|(device, inode)| {
        [device, inode]
            .iter()
            .all(|field| !field.is_empty() && field.bytes().all(|b| b.is_ascii_digit()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_cleanup_identity_keeps_both_numeric_fields_and_the_original_spelling() {
        let identity = "0002\t18446744073709551615";
        assert!(valid_device_inode(identity));
        assert_eq!(
            parse_line(b"0002\t18446744073709551615\r\n").unwrap(),
            identity
        );
        for bad in ["2", "2 3", "2\t", "2\t3\t4", "2\t3\n", "2\t-3"] {
            assert!(!valid_device_inode(bad), "{bad:?}");
        }
        assert!(parse_line(b"2\t3\n4\t5\n").is_err());
    }

    #[test]
    fn windows_local_path_classification_preserves_network_fallback() {
        for path in [
            r"C:\Release Data",
            "C:/Release Data",
            r"\\?\C:\Release Data",
        ] {
            assert!(local_absolute(Path::new(path)), "{path}");
            assert!(!network_path(path), "{path}");
        }
        for path in [
            r"C:Release Data",
            r"C:\Release Data\..\Elsewhere",
            "/c/Release Data",
        ] {
            assert!(!local_absolute(Path::new(path)), "{path}");
            assert!(!network_path(path), "{path}");
        }
        for path in [
            r"\\server\share\receipt.json",
            "//server/share/receipt.json",
            r"\\?\UNC\server\share",
        ] {
            assert!(!local_absolute(Path::new(path)), "{path}");
            assert!(network_path(path), "{path}");
        }
    }
}
