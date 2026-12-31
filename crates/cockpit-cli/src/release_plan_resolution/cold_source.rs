use anyhow::{Context, Result, ensure};
use cockpit_verification::{documentation_budget, documentation_reader};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::Path,
    process::Command,
};

const GUIDE: &str = ".ai/README.md";

fn observe_git(source: &Path, args: &[&str]) -> Result<std::process::Output> {
    let mut cmd = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            cmd.env_remove(key);
        }
    }
    cmd.current_dir(source)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(["--no-replace-objects", "-c", "core.fsmonitor=false"])
        .args(args);
    let output = cockpit_git::bounded_observation_command_output(
        cmd,
        cockpit_git::inherited_observation_deadline().context("missing release deadline")?,
        cockpit_git::MAX_BOUNDED_GIT_OUTPUT_BYTES,
    )?;
    Ok(output)
}

fn git(source: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let output = observe_git(source, args)?;
    ensure!(
        output.status.success(),
        "release source Git {} failed",
        args[0]
    );
    Ok(output.stdout)
}

fn check_source(source: &Path, commit: &str) -> Result<()> {
    ensure!(
        super::revision(commit) && source.canonicalize()? == source,
        "invalid release source"
    );
    ensure!(
        git(source, &["rev-parse", "--show-prefix"])? == b"\n"
            && git(source, &["rev-parse", "HEAD"])? == format!("{commit}\n").as_bytes(),
        "selected release source changed"
    );
    ensure!(
        git(
            source,
            &["ls-tree", "-z", commit, "--", ".ai/agent-interface.json"]
        )?
        .is_empty(),
        "generated interface belongs to the selected revision"
    );
    Ok(())
}

fn projection(listing: &[u8]) -> Result<BTreeMap<&str, &str>> {
    let mut files = BTreeMap::new();
    for record in std::str::from_utf8(listing)?.split_terminator('\0') {
        let (info, name) = record.split_once('\t').context("malformed source tree")?;
        let (kind, id) = info.rsplit_once(' ').context("missing source blob")?;
        if name == GUIDE {
            ensure!(kind == "100644 blob", "invalid source navigation");
        } else if matches!(
            name.split('/').next(),
            Some(".ai" | ".worktrees" | "dist" | "target")
        ) {
            continue;
        }
        ensure!(
            matches!(kind, "100644 blob" | "100755 blob") && super::revision(id),
            "unsupported source object"
        );
        ensure!(files.insert(name, id).is_none(), "duplicate Git member");
    }
    ensure!(files.contains_key(GUIDE), "missing source navigation");
    Ok(files)
}

fn inventory(root: &Path, folder: &Path, names: &mut BTreeSet<String>) -> Result<()> {
    for item in fs::read_dir(folder)? {
        let item = item?;
        let path = item.path();
        let kind = item.file_type()?;
        if kind.is_dir() {
            let before = names.len();
            inventory(root, &path, names)?;
            ensure!(names.len() > before, "unexpected empty directory");
        } else {
            ensure!(kind.is_file(), "unexpected source entry");
            let name = path
                .strip_prefix(root)?
                .to_str()
                .context("invalid source name")?
                .replace('\\', "/");
            ensure!(names.insert(name), "ambiguous source member");
        }
    }
    Ok(())
}

fn verify(source: &Path, commit: &str, root: &Path, files: &BTreeMap<&str, &str>) -> Result<()> {
    check_source(source, commit)?;
    ensure!(
        root.canonicalize()? == root && root.symlink_metadata()?.is_dir(),
        "source root changed"
    );
    outside_checkout(root)?;
    let mut names = BTreeSet::new();
    inventory(root, root, &mut names)?;
    ensure!(
        names.iter().map(String::as_str).eq(files.keys().copied()),
        "delivery membership differs"
    );
    let paths = names.iter().map(|name| root.join(name)).collect::<Vec<_>>();
    let mut expected = files.values();
    for group in paths.chunks(32) {
        let mut args = vec!["hash-object", "--no-filters", "--"];
        for path in group {
            args.push(path.to_str().context("invalid source path")?);
        }
        let ids = git(source, &args)?;
        let mut actual = std::str::from_utf8(&ids)?.lines();
        for _ in group {
            ensure!(
                actual.next() == expected.next().copied(),
                "source bytes differ from commit"
            );
        }
        ensure!(actual.next().is_none(), "unexpected source digest");
    }
    Ok(())
}

fn materialize(root: &Path, bytes: &[u8], members: &[String]) -> Result<()> {
    let mut inspected = members.iter();
    for item in tar::Archive::new(bytes).entries()? {
        let mut entry = item?;
        let kind = entry.header().entry_type();
        if kind.is_dir() || kind.is_pax_global_extensions() {
            continue;
        }
        let name = inspected.next().context("unexpected archive member")?;
        ensure!(
            kind.is_file() && entry.path()?.to_str() == Some(name.as_str()),
            "inspected member changed"
        );
        ensure!(
            name.split('/').all(|part| !matches!(part, "" | "." | ".."))
                && !name.contains(['\\', ':']),
            "invalid member"
        );
        let path = root.join(name);
        let parent = path.parent().context("missing member parent")?;
        fs::create_dir_all(parent)?;
        ensure!(
            parent.canonicalize()? == parent && parent.starts_with(root),
            "ambiguous export directory"
        );
        let mut file = fs::File::create_new(path)?;
        ensure!(
            io::copy(&mut entry, &mut file)? == entry.size(),
            "short source member"
        );
    }
    ensure!(inspected.next().is_none(), "incomplete archive");
    Ok(())
}

fn outside_checkout(root: &Path) -> Result<()> {
    for parent in root.ancestors() {
        match parent.join(".git").symlink_metadata() {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
            Ok(_) => anyhow::bail!("cold export must be outside a Git checkout"),
        }
    }
    Ok(())
}

// The historical tree locates the original objects. Only the independently
// reviewed FileRecord commitment in Reader establishes their editorial role.
fn selected_records(listing: &[u8], selected: &[u8]) -> Option<Vec<(String, String)>> {
    let mut records = Vec::new();
    for entry in std::str::from_utf8(listing).ok()?.split_terminator('\0') {
        let (oid, leaf) = entry.strip_prefix("100644 blob ")?.split_once('\t')?;
        if !super::revision(oid) || leaf.contains(['/', '\\']) || leaf.is_empty() {
            return None;
        }
        let name = format!("tests/ci/guardrail/reviews/{leaf}");
        let current = format!("100644 blob {oid}\t{name}");
        if !selected
            .split(|byte| *byte == 0)
            .any(|row| row == current.as_bytes())
        {
            return None;
        }
        records.push((name, oid.to_owned()));
    }
    Some(records)
}

const REVIEW_TREE: &str = "01e870560b5a33cff0cc111d5ab900725f46ac94";

fn review_tree_present(success: bool, output: &[u8], diagnostics: &[u8]) -> Result<bool> {
    ensure!(
        success && diagnostics.is_empty(),
        "cannot observe the reviewed source tree"
    );
    if output.is_empty() {
        return Ok(false);
    }
    ensure!(
        output == format!("{REVIEW_TREE}\n").as_bytes(),
        "unexpected reviewed source identity"
    );
    Ok(true)
}

fn structural_inputs(source: &Path, selected: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    // Look up the entire object ID in the local database without fetching.
    // Only a successful lookup with no matches means the tree is unavailable.
    let lookup = observe_git(
        source,
        &["rev-parse", &format!("--disambiguate={REVIEW_TREE}")],
    )?;
    if !review_tree_present(lookup.status.success(), &lookup.stdout, &lookup.stderr)? {
        return Ok(Vec::new());
    }
    let listing = git(source, &["ls-tree", "-z", REVIEW_TREE])?;
    let Some(records) = selected_records(&listing, selected) else {
        return Ok(Vec::new());
    };
    records
        .into_iter()
        .map(|(name, oid)| {
            let bytes = git(source, &["cat-file", "blob", &oid])?;
            Ok((name, bytes))
        })
        .collect()
}

pub(super) fn check(source: &Path, commit: &str) -> Result<i32> {
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    ] {
        ensure!(
            std::env::var_os(name).is_none(),
            "inherited repository override"
        );
    }
    check_source(source, commit)?;
    let listing = git(source, &["ls-tree", "-rz", commit])?;
    let files = projection(&listing)?;
    let guide = git(source, &["cat-file", "blob", files[GUIDE]])?;
    ensure!(!guide.is_empty(), "empty source navigation");
    let bytes = git(source, &["archive", "--format=tar", commit])?;
    let mut scratch = tempfile::Builder::new();
    scratch.prefix("cockpit-source-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        scratch.permissions(fs::Permissions::from_mode(0o700));
    }
    let private = scratch.tempdir()?;
    let parent = private.path().canonicalize()?;
    outside_checkout(&parent)?;
    let archive = parent.join("source.tar");
    fs::File::create_new(&archive)?.write_all(&bytes)?;
    let inspected = cockpit_release::archive::inspect_source_archive_with_guide(&archive, &guide)?;
    ensure!(fs::read(&archive)? == bytes, "archive bytes changed");
    ensure!(
        inspected.members.len() == files.len()
            && inspected
                .members
                .iter()
                .all(|name| files.contains_key(name.as_str())),
        "export differs from selected tree"
    );
    let root = parent.join("source");
    fs::create_dir(&root)?;
    materialize(&root, &bytes, &inspected.members)?;
    verify(source, commit, &root, &files)?;
    println!("Verified {} source files at {commit}", files.len());
    let deadline =
        cockpit_git::inherited_observation_deadline().context("missing release deadline")?;
    let budget = documentation_budget::check_exported_source(&root, source, commit, deadline);
    let after_budget = verify(source, commit, &root, &files);
    let report = budget?;
    after_budget?;
    println!("{report}");
    let records = structural_inputs(source, &listing)?;
    let result = documentation_reader::check_exported_source(&root, &records);
    let after_reader = verify(source, commit, &root, &files);
    result?;
    after_reader?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_projection_keeps_navigation_and_nested_sources() {
        let listing = [
            GUIDE,
            ".ai/local",
            "target/file",
            "src/targeted/guide.md",
            "AGENTS.md",
        ]
        .map(|name| format!("100644 blob {}\t{name}\0", "a".repeat(40)))
        .concat();
        let files = projection(listing.as_bytes()).unwrap();
        assert_eq!(
            files.keys().copied().collect::<Vec<_>>(),
            [GUIDE, "AGENTS.md", "src/targeted/guide.md"]
        );
    }

    #[test]
    fn regular_source_files_materialize_without_text_conversion() {
        let root = tempfile::tempdir().unwrap();
        let mut archive = tar::Builder::new(Vec::new());
        let bytes = b"guide\r\n";
        let mut header = tar::Header::new_gnu();
        header.set_mode(0o644);
        header.set_size(bytes.len() as u64);
        header.set_cksum();
        archive
            .append_data(&mut header, GUIDE, bytes.as_slice())
            .unwrap();
        let directory = root.path().canonicalize().unwrap();
        materialize(
            &directory,
            &archive.into_inner().unwrap(),
            &[GUIDE.to_owned()],
        )
        .unwrap();
        assert_eq!(fs::read(directory.join(GUIDE)).unwrap(), bytes);
    }

    #[test]
    fn only_a_confirmed_empty_lookup_means_no_review_tree() {
        let present = format!("{REVIEW_TREE}\n");
        assert!(review_tree_present(true, present.as_bytes(), b"").unwrap());
        assert!(!review_tree_present(true, b"", b"").unwrap());
        assert!(review_tree_present(false, b"", b"").is_err());
        assert!(review_tree_present(true, b"", b"read error").is_err());
        assert!(review_tree_present(true, b"unexpected\n", b"").is_err());
    }

    #[test]
    fn reviewed_listing_requires_all_selected_versions() {
        let oid = "a".repeat(40);
        let other = "b".repeat(40);
        let listing = format!("100644 blob {oid}\tfirst.md\x00100644 blob {other}\tsecond.md\0");
        let first = format!("100644 blob {oid}\ttests/ci/guardrail/reviews/first.md\0");
        let both = format!("{first}100644 blob {other}\ttests/ci/guardrail/reviews/second.md\0");
        let records = |input: &str| selected_records(listing.as_bytes(), input.as_bytes());
        assert_eq!(records(&both).unwrap().len(), 2);
        assert!(records(&both.replace(&other, &oid)).is_none());
        assert!(records(&both.replace("100644", "100755")).is_none());
        assert!(records(&first).is_none());
    }
}
