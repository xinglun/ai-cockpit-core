use anyhow::{Context, Result, bail};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Output},
};

pub struct SourceCheckout {
    root: PathBuf,
    excluded: Option<PathBuf>,
}

impl SourceCheckout {
    pub fn new(root: &Path, output: &Path) -> Result<Self> {
        let root = root
            .canonicalize()
            .context("resolve source checkout root")?;
        if !root.is_dir() {
            bail!("source checkout root must be a directory");
        }
        let excluded = source_checkout_exclusion(&root, output)?;
        Ok(Self { root, excluded })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn excluded(&self) -> Option<&Path> {
        self.excluded.as_deref()
    }

    pub fn paths(&self) -> Result<Vec<PathBuf>> {
        self.paths_with(Command::output)
    }

    pub fn paths_with(
        &self,
        output: impl FnOnce(&mut Command) -> io::Result<Output>,
    ) -> Result<Vec<PathBuf>> {
        source_paths(&self.root, self.excluded(), output)
    }
}

fn source_checkout_exclusion(root: &Path, output: &Path) -> Result<Option<PathBuf>> {
    let absolute = if output.is_dir() {
        Some(
            output
                .canonicalize()
                .context("resolve source checkout output directory")?,
        )
    } else if let Some(name) = output.file_name() {
        let parent = output
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        if parent.is_dir() {
            Some(
                parent
                    .canonicalize()
                    .context("resolve source checkout output parent")?
                    .join(name),
            )
        } else {
            None
        }
    } else {
        None
    };
    Ok(absolute
        .and_then(|path| path.strip_prefix(root).ok().map(Path::to_owned))
        .map(|path| {
            if path.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                path
            }
        }))
}

fn source_paths(
    root: &Path,
    excluded: Option<&Path>,
    output: impl FnOnce(&mut Command) -> io::Result<Output>,
) -> Result<Vec<PathBuf>> {
    let listing = output(Command::new("git").current_dir(root).args([
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
    ]))
    .context("start Git source manifest inventory")?;
    if !listing.status.success() {
        anyhow::bail!(
            "list Git source paths: {}",
            String::from_utf8_lossy(&listing.stderr).trim_end()
        );
    }
    let mut paths = Vec::new();
    for bytes in listing
        .stdout
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
    {
        let value = std::str::from_utf8(bytes)
            .context("source manifest path list contains non-UTF-8 path")?;
        paths.push(PathBuf::from(value));
    }
    let ai = Path::new(".ai");
    if root.join(ai).is_dir() {
        paths.push(ai.to_path_buf());
        if !root.join(ai).is_symlink() {
            collect_source_metadata_paths(root, ai, &mut paths)?;
        }
    }
    paths.retain(|path| excluded.is_none_or(|excluded| !path.starts_with(excluded)));
    Ok(paths)
}

fn collect_source_metadata_paths(
    root: &Path,
    directory: &Path,
    paths: &mut Vec<PathBuf>,
) -> Result<()> {
    for entry in fs::read_dir(root.join(directory))
        .with_context(|| format!("list source manifest directory {}", directory.display()))?
    {
        let entry = entry?;
        let relative = directory.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            collect_source_metadata_paths(root, &relative, paths)?;
        }
        paths.push(relative);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkout_inventory_uses_one_git_listing_and_keeps_hidden_metadata() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().canonicalize().unwrap();
        assert!(
            Command::new("git")
                .current_dir(&root)
                .args(["init", "-q"])
                .status()
                .unwrap()
                .success()
        );
        fs::write(root.join(".gitignore"), ".ai/\n").unwrap();
        fs::create_dir_all(root.join(".ai/physical-output")).unwrap();
        fs::write(root.join(".ai/state.json"), b"{}").unwrap();
        fs::write(root.join(".ai/physical-output/not-source"), b"x").unwrap();
        fs::write(root.join("source.txt"), b"source").unwrap();
        let checkout = SourceCheckout::new(&root, &root.join(".ai/physical-output")).unwrap();
        let mut invocations = 0;
        let paths = checkout
            .paths_with(|command| {
                invocations += 1;
                assert_eq!(command.get_program(), "git");
                assert_eq!(command.get_current_dir(), Some(root.as_path()));
                assert_eq!(
                    command.get_args().collect::<Vec<_>>(),
                    [
                        "ls-files",
                        "-z",
                        "--cached",
                        "--others",
                        "--exclude-standard"
                    ]
                );
                command.output()
            })
            .unwrap();
        assert_eq!(invocations, 1);
        assert!(paths.contains(&PathBuf::from(".ai/state.json")));
        assert!(paths.contains(&PathBuf::from("source.txt")));
        assert!(
            !paths
                .iter()
                .any(|path| path.starts_with(".ai/physical-output"))
        );
    }
}
