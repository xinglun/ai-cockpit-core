use std::{
    collections::BTreeSet,
    fs, io,
    path::{Component, Path, PathBuf},
    process::Command,
};

pub(super) fn all(root: &Path) -> io::Result<BTreeSet<PathBuf>> {
    match fs::symlink_metadata(root.join(".git")) {
        Ok(_) => indexed(root),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let mut paths = BTreeSet::new();
            source_files(root, Path::new(""), &mut paths)?;
            Ok(paths)
        }
        Err(error) => Err(error),
    }
}

fn indexed(root: &Path) -> io::Result<BTreeSet<PathBuf>> {
    let mut command = Command::new("git");
    command
        .current_dir(root)
        .args(["ls-files", "--cached", "-z", "--", ":(icase)*.md"]);
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(|name| name.starts_with("GIT_")) {
            command.env_remove(name);
        }
    }
    let output = command.output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "cannot list tracked Markdown: {}",
            String::from_utf8_lossy(&output.stderr).trim_end()
        )));
    }
    output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|line| !line.is_empty())
        .map(|line| {
            let name = std::str::from_utf8(line).map_err(io::Error::other)?;
            let path = PathBuf::from(name);
            if path
                .components()
                .any(|component| !matches!(component, Component::Normal(_)))
            {
                return Err(io::Error::other(format!(
                    "tracked Markdown path is not repository-relative: {name}"
                )));
            }
            Ok(path)
        })
        .collect()
}

fn source_files(root: &Path, relative: &Path, paths: &mut BTreeSet<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(root.join(relative))? {
        let entry = entry?;
        let child = relative.join(entry.file_name());
        let kind = entry.file_type()?;
        if child
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
        {
            paths.insert(child.clone());
        }
        if kind.is_dir() && !matches!(child.to_str(), Some(".git" | "target")) {
            source_files(root, &child, paths)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(root: &Path, args: &[&str]) {
        assert!(
            Command::new("git")
                .current_dir(root)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }

    #[test]
    fn markdown_inventory_covers_nested_non_docs_and_root_guides() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path();
        fs::create_dir(path.join("outside")).unwrap();
        for name in ["AGENTS.md", "outside/guide.MD", "outside/temporary.md"] {
            fs::write(path.join(name), "").unwrap();
        }
        assert_eq!(all(path).unwrap().len(), 3);
        git(path, &["init", "--quiet"]);
        git(path, &["add", "--", "AGENTS.md", "outside/guide.MD"]);
        let found = all(path).unwrap();
        assert_eq!(
            found,
            BTreeSet::from([
                PathBuf::from("AGENTS.md"),
                PathBuf::from("outside/guide.MD")
            ])
        );
    }
}
