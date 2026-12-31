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

fn local_git(root: &Path) -> Command {
    let mut command = Command::new("git");
    command.current_dir(root);
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(|name| name.starts_with("GIT_")) {
            command.env_remove(name);
        }
    }
    command
}

// The original review tree locates versions only. Their editorial role is
// established separately by Reader's independently reviewed projection.
const REVIEW_TREE: &str = "01e870560b5a33cff0cc111d5ab900725f46ac94";

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Checkout {
    root: PathBuf,
    commit: String,
    tree: String,
    pub(super) records: Vec<super::SourceRecord>,
}

fn git_output(root: &Path, args: &[&str]) -> io::Result<Vec<u8>> {
    let output = local_git(root)
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args(args)
        .output()?;
    if !output.status.success() || !output.stderr.is_empty() {
        return Err(io::Error::other(format!(
            "cannot verify Markdown checkout: {}",
            String::from_utf8_lossy(&output.stderr).trim_end()
        )));
    }
    Ok(output.stdout)
}

fn object_id(line: &[u8]) -> io::Result<&str> {
    let id = std::str::from_utf8(line).map_err(io::Error::other)?;
    if id.len() != 40 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(io::Error::other("invalid Markdown Git object identity"));
    }
    Ok(id)
}

fn selected_paths(
    listing: &[u8],
    selected: &[u8],
    index: &[u8],
) -> io::Result<Option<Vec<String>>> {
    let mut paths = Vec::new();
    for row in std::str::from_utf8(listing)
        .map_err(io::Error::other)?
        .split_terminator('\0')
    {
        let Some((id, leaf)) = row
            .strip_prefix("100644 blob ")
            .and_then(|v| v.split_once('\t'))
        else {
            return Ok(None);
        };
        object_id(id.as_bytes())?;
        if leaf.is_empty() || matches!(leaf, "." | "..") || leaf.contains(['/', '\\']) {
            return Ok(None);
        }
        let name = format!("tests/ci/guardrail/reviews/{leaf}");
        let committed = format!("100644 blob {id}\t{name}");
        let staged = format!("100644 {id} 0\t{name}");
        if !selected
            .split(|b| *b == 0)
            .any(|v| v == committed.as_bytes())
            || !index.split(|b| *b == 0).any(|v| v == staged.as_bytes())
        {
            return Ok(None);
        }
        paths.push(name);
    }
    Ok(Some(paths))
}

pub(super) fn checkout(root: &Path) -> io::Result<Option<Checkout>> {
    match fs::symlink_metadata(root.join(".git")) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
        Ok(meta) if !(meta.is_dir() || meta.is_file()) => return Ok(None),
        Ok(_) => {}
    }
    let top = git_output(root, &["rev-parse", "--show-toplevel"])?;
    let top = std::str::from_utf8(&top).map_err(io::Error::other)?;
    let top = top
        .strip_suffix('\n')
        .ok_or_else(|| io::Error::other("missing Git root"))?;
    let actual = fs::canonicalize(root)?;
    if !Path::new(top).is_absolute() || fs::canonicalize(top)? != actual {
        return Ok(None);
    }
    let lookup = git_output(
        root,
        &["rev-parse", &format!("--disambiguate={REVIEW_TREE}")],
    )?;
    if lookup.is_empty() {
        return Ok(None);
    }
    if lookup != format!("{REVIEW_TREE}\n").as_bytes() {
        return Err(io::Error::other("unexpected Markdown review object"));
    }
    let head = git_output(root, &["rev-parse", "--revs-only", "HEAD"])?;
    if head.is_empty() {
        return Ok(None);
    }
    let commit = object_id(head.strip_suffix(b"\n").unwrap_or(&head))?.to_owned();
    let tree = git_output(
        root,
        &["rev-parse", "--verify", &format!("{commit}^{{tree}}")],
    )?;
    let tree = object_id(tree.strip_suffix(b"\n").unwrap_or(&tree))?.to_owned();
    let prefix = "tests/ci/guardrail/reviews/";
    let listing = git_output(root, &["ls-tree", "-z", REVIEW_TREE])?;
    let selected = git_output(root, &["ls-tree", "-rz", &tree, "--", prefix])?;
    let index = git_output(root, &["ls-files", "--stage", "-z", "--", prefix])?;
    let Some(paths) = selected_paths(&listing, &selected, &index)? else {
        return Ok(None);
    };
    let mut records = Vec::with_capacity(paths.len());
    for name in paths {
        let full = root.join(&name);
        if !fs::symlink_metadata(&full)?.is_file() {
            return Ok(None);
        }
        records.push((name, fs::read(full)?));
    }
    Ok(Some(Checkout {
        root: actual,
        commit,
        tree,
        records,
    }))
}

fn indexed(root: &Path) -> io::Result<BTreeSet<PathBuf>> {
    let mut command = local_git(root);
    command.args(["ls-files", "--cached", "-z", "--", ":(icase)*.md"]);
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
    fn checkout_requires_the_reviewed_tree_and_stage_zero_versions_together() {
        let id = "1".repeat(40);
        let name = "tests/ci/guardrail/reviews/sample.md";
        let listing = format!("100644 blob {id}\tsample.md\0");
        let tree = format!("100644 blob {id}\t{name}\0");
        let index = format!("100644 {id} 0\t{name}\0");
        let observed = |t: &str, i: &str| {
            selected_paths(listing.as_bytes(), t.as_bytes(), i.as_bytes()).unwrap()
        };
        assert_eq!(observed(&tree, &index), Some(vec![name.to_owned()]));
        assert!(observed("", &index).is_none());
        assert!(observed(&tree, "").is_none());
        assert!(observed(&tree, &index.replace(" 0\t", " 1\t")).is_none());
        assert!(observed(&tree.replace(&id, &"2".repeat(40)), &index).is_none());
    }

    #[test]
    fn standalone_and_new_worktrees_keep_full_editorial_checks() {
        let root = tempfile::tempdir().unwrap();
        assert!(checkout(root.path()).unwrap().is_none());
        git(root.path(), &["init", "--quiet"]);
        assert!(checkout(root.path()).unwrap().is_none());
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
