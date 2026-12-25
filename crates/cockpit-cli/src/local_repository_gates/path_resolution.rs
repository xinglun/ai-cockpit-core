use anyhow::{Context, Result, bail};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

pub(crate) fn resolve_repo_file(repository: &Path, path: &Path, label: &str) -> Result<PathBuf> {
    let repository = repository
        .canonicalize()
        .context("resolve repository file root")?;
    if !repository.is_dir() {
        bail!("repository file root must be a directory")
    }
    if !path.is_absolute()
        && path
            .components()
            .any(|part| matches!(part, Component::Prefix(_) | Component::RootDir))
    {
        bail!("{label} must be absolute or repository-relative")
    }
    #[cfg(windows)]
    if path
        .components()
        .any(|part| matches!(part, Component::Normal(name) if name.to_string_lossy().contains(':')))
    {
        bail!("{label} cannot name a Windows alternate data stream")
    }
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        repository.join(path)
    };
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        bail!("{label} path cannot contain parent traversal")
    }
    let metadata = fs::symlink_metadata(&path).with_context(|| format!("resolve {label}"))?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        bail!("{label} must be a regular non-symlink file")
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            bail!("{label} cannot be a Windows reparse point")
        }
    }
    let canonical = path
        .canonicalize()
        .with_context(|| format!("canonicalize {label}"))?;
    if !canonical.starts_with(&repository) {
        bail!("{label} must be inside the repository")
    }
    Ok(canonical)
}
