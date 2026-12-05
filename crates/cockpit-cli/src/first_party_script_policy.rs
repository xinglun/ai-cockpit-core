use anyhow::{Context, Result, bail};
use clap::Parser;
use cockpit_repository::rust_source_comment_and_doc_ranges;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

#[derive(Debug, Parser)]
struct PolicyCommand {
    #[arg(long)]
    repo: PathBuf,
    #[arg(long)]
    base: String,
    #[arg(long)]
    head: String,
}

pub fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    let input = std::iter::once(OsString::from("__first-party-script-policy")).chain(arguments);
    let options = match PolicyCommand::try_parse_from(input) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            return error.exit_code();
        }
    };
    if let Err(error) = reject_new_scripts(&options.repo, &options.base, &options.head) {
        eprintln!("{error:#}");
        return 1;
    }
    println!("first-party Python and shell source policy passed; Rust comment policy passed");
    0
}

#[derive(Clone)]
struct TreeEntry {
    mode: String,
    object_id: String,
}

pub fn reject_new_scripts(repository: &Path, base: &str, head: &str) -> Result<()> {
    let base_commit = resolve_commit(repository, base)?;
    let head_commit = resolve_commit(repository, head)?;
    if !run_git(
        repository,
        &["merge-base", "--is-ancestor", &base_commit, &head_commit],
    )?
    .status
    .success()
    {
        bail!("Rust-only source check requires an explicit ancestor base commit")
    }
    let baseline = tree(repository, &base_commit)?;
    let current = tree(repository, &head_commit)?;
    let baseline_script_blobs = baseline_script_blobs(repository, &baseline)?;
    let mut findings = BTreeSet::<Vec<u8>>::new();
    for (path, entry) in &current {
        if baseline.contains_key(path) || is_test_data_path(path) {
            continue;
        }
        if is_script_path(path) {
            findings.insert(path.clone());
            continue;
        }
        if is_executable(&entry.mode) && has_python_or_shell_shebang(repository, &entry.object_id)?
        {
            findings.insert(path.clone());
            continue;
        }
        if is_documentation_path(path) {
            continue;
        }
        if baseline_script_blobs.contains(&entry.object_id) {
            findings.insert(path.clone());
            continue;
        }
        if is_declarative_path(path) || is_native_source_path(path) {
            continue;
        }
        if has_python_or_shell_shebang(repository, &entry.object_id)? {
            findings.insert(path.clone());
        }
    }
    let renames = renamed_paths(repository, &base_commit, &head_commit)?;
    for (old_path, new_path) in &renames {
        if is_script_path(old_path)
            && !is_test_data_path(new_path)
            && !is_documentation_path(new_path)
        {
            findings.insert(new_path.clone());
        }
    }
    if findings.is_empty() {
        return reject_rust_comments(repository, &current);
    }
    let paths = findings
        .iter()
        .map(|path| escape_path(path))
        .collect::<Vec<_>>()
        .join(", ");
    bail!(
        "new first-party Python or shell script detected between {base_commit} and {head_commit}: {paths}"
    )
}

fn reject_rust_comments(repository: &Path, current: &BTreeMap<Vec<u8>, TreeEntry>) -> Result<()> {
    let mut violations = Vec::new();
    for (path, entry) in current {
        if !has_extension(path, b"rs") {
            continue;
        }
        let path = escape_path(path);
        if !regular_source(entry) {
            bail!("Rust comment policy requires regular committed source: {path}");
        }
        let after = read_rust_source(repository, entry, &path)?;
        for span in rust_source_comment_and_doc_ranges(&after)
            .with_context(|| format!("Rust comment policy could not analyze {path}"))?
        {
            let text = comment_text(&after[span.clone()]);
            if exact_license_header(&after, span.start, text) {
                continue;
            }
            let line = 1 + after.as_bytes()[..span.start]
                .iter()
                .filter(|byte| **byte == b'\n')
                .count();
            violations.push(format!("{path}:{line}"));
        }
    }
    if !violations.is_empty() {
        bail!(
            "Rust source comment detected: {}; express behavior in names, types, and tests",
            violations.join(", ")
        );
    }
    Ok(())
}

fn regular_source(entry: &TreeEntry) -> bool {
    matches!(entry.mode.as_str(), "100644" | "100755")
}

fn comment_text(text: &str) -> &str {
    if text.starts_with("//") {
        text.strip_suffix('\r').unwrap_or(text)
    } else {
        text
    }
}

fn exact_license_header(source: &str, offset: usize, comment: &str) -> bool {
    let prefix = &source[..offset];
    matches!(prefix, "" | "\u{feff}") && comment == "// SPDX-License-Identifier: MIT"
}

fn read_rust_source(repository: &Path, entry: &TreeEntry, path: &str) -> Result<String> {
    let output = run_git(repository, &["cat-file", "blob", &entry.object_id])?;
    if !output.status.success() {
        bail!("Rust comment policy could not read committed source: {path}");
    }
    String::from_utf8(output.stdout)
        .with_context(|| format!("Rust comment policy requires UTF-8 source: {path}"))
}

fn resolve_commit(repository: &Path, revision: &str) -> Result<String> {
    let revision = format!("{revision}^{{commit}}");
    let output = run_git(
        repository,
        &["rev-parse", "--verify", "--end-of-options", &revision],
    )?;
    if !output.status.success() {
        bail!("Rust-only source check could not resolve its explicit Git base or head")
    }
    String::from_utf8(output.stdout)
        .context("Git commit identifier is not UTF-8")
        .map(|value| value.trim().to_owned())
}

fn tree(repository: &Path, commit: &str) -> Result<BTreeMap<Vec<u8>, TreeEntry>> {
    let output = run_git(
        repository,
        &["ls-tree", "-r", "-z", "--full-tree", "-l", commit],
    )?;
    if !output.status.success() {
        bail!("Rust-only source check could not read a committed Git tree")
    }
    let mut entries = BTreeMap::new();
    for record in output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|item| !item.is_empty())
    {
        let separator = record
            .iter()
            .position(|byte| *byte == b'\t')
            .context("Git tree entry has no path separator")?;
        let header = std::str::from_utf8(&record[..separator])
            .context("Git tree entry header is not UTF-8")?;
        let fields = header.split_ascii_whitespace().collect::<Vec<_>>();
        if fields.len() != 4 || fields[1] != "blob" {
            bail!("Git tree entry does not have the expected blob fields")
        }
        entries.insert(
            record[separator + 1..].to_vec(),
            TreeEntry {
                mode: fields[0].to_owned(),
                object_id: fields[2].to_owned(),
            },
        );
    }
    Ok(entries)
}

fn baseline_script_blobs(
    repository: &Path,
    baseline: &BTreeMap<Vec<u8>, TreeEntry>,
) -> Result<BTreeSet<String>> {
    let mut blobs = BTreeSet::new();
    for (path, entry) in baseline {
        if is_test_data_path(path) || is_documentation_path(path) {
            continue;
        }
        if is_script_path(path)
            || (is_executable(&entry.mode)
                && has_python_or_shell_shebang(repository, &entry.object_id)?)
        {
            blobs.insert(entry.object_id.clone());
        }
    }
    Ok(blobs)
}

fn renamed_paths(repository: &Path, base: &str, head: &str) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
    let output = run_git(
        repository,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--find-renames=50%",
            "--name-status",
            "-z",
            base,
            head,
        ],
    )?;
    if !output.status.success() {
        bail!("Rust-only source check could not compare the explicit Git trees")
    }
    let fields = output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|field| !field.is_empty())
        .collect::<Vec<_>>();
    let mut result = Vec::new();
    let mut index = 0;
    while index < fields.len() {
        let status = fields[index];
        index += 1;
        if status
            .first()
            .is_some_and(|value| matches!(value, b'R' | b'C'))
        {
            if index + 1 >= fields.len() {
                bail!("Git rename record is incomplete")
            }
            result.push((fields[index].to_vec(), fields[index + 1].to_vec()));
            index += 2;
        } else {
            if index >= fields.len() {
                bail!("Git change record is incomplete")
            }
            index += 1;
        }
    }
    Ok(result)
}

fn has_python_or_shell_shebang(repository: &Path, object_id: &str) -> Result<bool> {
    let mut child = Command::new("git")
        .args(["cat-file", "blob", object_id])
        .current_dir(repository)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("start Git blob reader for Rust-only source check")?;
    let mut stdout = child.stdout.take().context("open Git blob reader output")?;
    let mut prefix = Vec::with_capacity(256);
    stdout.by_ref().take(256).read_to_end(&mut prefix)?;
    io::copy(&mut stdout, &mut io::sink()).context("drain Git blob reader")?;
    if !child.wait().context("wait for Git blob reader")?.success() {
        bail!("Git could not read a committed source blob")
    }
    Ok(is_python_or_shell_shebang(&prefix))
}

fn is_python_or_shell_shebang(bytes: &[u8]) -> bool {
    let line = bytes
        .split(|byte| *byte == b'\n')
        .next()
        .unwrap_or_default();
    let Ok(line) = std::str::from_utf8(line) else {
        return false;
    };
    let Some(interpreter) = line.strip_prefix("#!") else {
        return false;
    };
    let mut words = interpreter.split_ascii_whitespace();
    let Some(first) = words.next() else {
        return false;
    };
    let candidate = if command_name(first) == "env" {
        words
            .find(|word| !word.starts_with('-') && !word.contains('='))
            .unwrap_or_default()
    } else {
        first
    };
    let name = command_name(candidate).to_ascii_lowercase();
    name.starts_with("python")
        || [
            "sh",
            "bash",
            "dash",
            "ash",
            "zsh",
            "ksh",
            "mksh",
            "fish",
            "csh",
            "tcsh",
            "pwsh",
            "powershell",
        ]
        .contains(&name.as_str())
}

fn command_name(command: &str) -> &str {
    command.rsplit(['/', '\\']).next().unwrap_or(command)
}

fn is_script_path(path: &[u8]) -> bool {
    [
        b"py".as_slice(),
        b"pyw",
        b"sh",
        b"bash",
        b"zsh",
        b"ksh",
        b"mksh",
        b"fish",
        b"csh",
        b"tcsh",
        b"ps1",
        b"psm1",
        b"bat",
        b"cmd",
        b"command",
    ]
    .iter()
    .any(|extension| has_extension(path, extension))
}

fn is_test_data_path(path: &[u8]) -> bool {
    let mut components = path.split(|byte| *byte == b'/');
    if components.next() != Some(b"tests".as_slice()) {
        return false;
    }
    let data_dirs = [
        b"fixture".as_slice(),
        b"fixtures",
        b"data",
        b"testdata",
        b"test-data",
        b"snapshots",
    ];
    components.any(|component| data_dirs.contains(&component))
}

fn is_documentation_path(path: &[u8]) -> bool {
    path.starts_with(b"docs/")
        || path.starts_with(b"doc/")
        || [b"md".as_slice(), b"markdown", b"rst", b"adoc"]
            .iter()
            .any(|extension| has_extension(path, extension))
}

fn is_declarative_path(path: &[u8]) -> bool {
    [
        b"json".as_slice(),
        b"json5",
        b"jsonl",
        b"yaml",
        b"yml",
        b"toml",
        b"xml",
        b"csv",
        b"tsv",
        b"lock",
        b"ini",
        b"conf",
        b"properties",
    ]
    .iter()
    .any(|extension| has_extension(path, extension))
}

fn is_native_source_path(path: &[u8]) -> bool {
    [
        b"rs".as_slice(),
        b"c",
        b"h",
        b"cc",
        b"cpp",
        b"cxx",
        b"go",
        b"java",
        b"kt",
        b"kts",
        b"swift",
        b"cs",
        b"m",
        b"mm",
    ]
    .iter()
    .any(|extension| has_extension(path, extension))
}

fn has_extension(path: &[u8], extension: &[u8]) -> bool {
    let name = path.rsplit(|byte| *byte == b'/').next().unwrap_or(path);
    let Some(dot) = name.iter().rposition(|byte| *byte == b'.') else {
        return false;
    };
    name[dot + 1..].eq_ignore_ascii_case(extension)
}

fn is_executable(mode: &str) -> bool {
    mode == "100755"
}

fn escape_path(path: &[u8]) -> String {
    path.iter()
        .flat_map(|byte| std::ascii::escape_default(*byte))
        .map(char::from)
        .collect()
}

fn run_git(repository: &Path, arguments: &[&str]) -> Result<Output> {
    Command::new("git")
        .args(arguments)
        .current_dir(repository)
        .stdin(Stdio::null())
        .output()
        .context("run read-only Git source check")
}

#[cfg(test)]
mod tests {
    use super::reject_new_scripts;
    use std::fs;
    use std::path::Path;
    use std::process::{Command, Output};

    fn git(root: &Path, arguments: &[&str]) -> Output {
        let output = Command::new("git")
            .args(arguments)
            .current_dir(root)
            .output()
            .expect("synthetic Git command");
        assert!(
            output.status.success(),
            "git {:?}: {}",
            arguments,
            String::from_utf8_lossy(&output.stderr)
        );
        output
    }

    fn repository() -> tempfile::TempDir {
        let root = tempfile::tempdir().expect("synthetic repository directory");
        git(root.path(), &["init", "-q"]);
        git(root.path(), &["config", "user.name", "Policy fixture"]);
        git(
            root.path(),
            &["config", "user.email", "policy-fixture@example.invalid"],
        );
        fs::create_dir_all(root.path().join("src")).expect("Rust source directory");
        fs::write(root.path().join("src/lib.rs"), "pub fn fixture() {}\n")
            .expect("synthetic Rust source");
        git(root.path(), &["add", "."]);
        git(root.path(), &["commit", "-qm", "synthetic base"]);
        root
    }

    fn add_and_commit(root: &Path, path: &str, bytes: &[u8]) {
        let destination = root.join(path);
        fs::create_dir_all(destination.parent().expect("file parent"))
            .expect("create synthetic path");
        fs::write(destination, bytes).expect("write synthetic file");
        git(root, &["add", path]);
        git(root, &["commit", "-qm", "synthetic change"]);
    }

    fn head(root: &Path) -> String {
        String::from_utf8(git(root, &["rev-parse", "HEAD"]).stdout)
            .expect("commit identifier")
            .trim()
            .to_owned()
    }

    #[test]
    fn newly_added_python_and_shell_paths_are_rejected() {
        for (path, body) in [
            ("tests/ci/new_check.py", b"print('fixture')\n".as_slice()),
            ("tests/ci/new_check.sh", b"#!/bin/sh\nprintf fixture\n"),
        ] {
            let root = repository();
            let base = head(root.path());
            add_and_commit(root.path(), path, body);
            let error = reject_new_scripts(root.path(), &base, &head(root.path()))
                .expect_err("new script must be rejected");
            assert!(format!("{error:#}").contains(path));
        }
    }

    #[test]
    fn inherited_scripts_docs_configuration_and_fixture_data_are_allowed() {
        let root = repository();
        add_and_commit(
            root.path(),
            "tests/ci/legacy_helper.sh",
            b"#!/bin/sh\nprintf legacy\n",
        );
        let base = head(root.path());
        add_and_commit(
            root.path(),
            "docs/migration.md",
            b"#!/bin/sh\nRun python3 helper.py and shell commands in this example.\n",
        );
        add_and_commit(
            root.path(),
            "tests/fixtures/fixture.sh",
            b"#!/bin/sh\nprintf literal-fixture\n",
        );
        add_and_commit(
            root.path(),
            "tests/ci/fixture.json",
            br##"{"command":"python3 helper.py","example":"#!/bin/sh"}"##,
        );
        add_and_commit(
            root.path(),
            "tests/ci/policy-fixture.yml",
            b"steps:\n  - run: python3 helper.py\n",
        );
        add_and_commit(
            root.path(),
            "src/new.rs",
            b"#![allow(dead_code)]\nconst EXAMPLE: &str = \"#!/bin/sh\";\n",
        );
        assert!(reject_new_scripts(root.path(), &base, &head(root.path())).is_ok());
    }

    #[test]
    fn cargo_metadata_is_allowed_and_other_first_party_interpreter_inputs_are_rejected() {
        let root = repository();
        let base = head(root.path());
        for (path, content) in [
            (
                "Cargo.toml",
                b"[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"
                    .as_slice(),
            ),
            (
                "Cargo.lock",
                b"version = 4\n\n[[package]]\nname = \"fixture\"\nversion = \"0.1.0\"\n",
            ),
            ("src/new.rs", b"pub fn read_only() {}\n"),
        ] {
            add_and_commit(root.path(), path, content);
        }
        let rust_head = head(root.path());
        assert!(reject_new_scripts(root.path(), &base, &rust_head).is_ok());

        for (path, content) in [
            (
                "tools/shell_probe",
                b"#!/bin/sh\nprintf fixture\n".as_slice(),
            ),
            ("tools/sample.ps1", b"Write-Output 'fixture'\n"),
            (
                "tools/powershell_probe",
                b"#!/usr/bin/env pwsh\nWrite-Output 'fixture'\n",
            ),
        ] {
            add_and_commit(root.path(), path, content);
        }
        let error = reject_new_scripts(root.path(), &rust_head, &head(root.path()))
            .expect_err("new interpreter sources must be rejected");
        assert!(
            error
                .to_string()
                .ends_with(": tools/powershell_probe, tools/sample.ps1, tools/shell_probe"),
            "{error}"
        );
    }

    #[test]
    fn renamed_script_is_rejected() {
        let root = repository();
        add_and_commit(
            root.path(),
            "tools/check.sh",
            b"#!/bin/sh\nprintf 'the same helper'\n",
        );
        let base = head(root.path());
        git(root.path(), &["mv", "tools/check.sh", "tools/check.txt"]);
        fs::write(
            root.path().join("tools/check.txt"),
            b"#!/bin/sh\nprintf 'the same helper'\nprintf 'one changed line'\n",
        )
        .expect("modify renamed script");
        git(root.path(), &["add", "tools/check.txt"]);
        git(root.path(), &["commit", "-qm", "rename synthetic script"]);
        let error = reject_new_scripts(root.path(), &base, &head(root.path()))
            .expect_err("renamed script must be rejected");
        assert!(format!("{error:#}").contains("tools/check.txt"));
    }

    #[test]
    fn extensionless_python_is_rejected_and_invalid_base_fails_closed() {
        let root = repository();
        let base = head(root.path());
        add_and_commit(
            root.path(),
            "tools/check",
            b"#!/usr/bin/env -S python3 -u\nprint('fixture')\n",
        );
        git(root.path(), &["update-index", "--chmod=+x", "tools/check"]);
        git(root.path(), &["commit", "--amend", "--no-edit"]);
        let error = reject_new_scripts(root.path(), &base, &head(root.path()))
            .expect_err("interpreter script must be rejected");
        assert!(format!("{error:#}").contains("tools/check"));
        let error = reject_new_scripts(root.path(), "missing-base", "HEAD")
            .expect_err("missing baseline must fail closed");
        assert!(format!("{error:#}").contains("resolve"));
    }

    #[test]
    fn release_policy_baseline_cannot_be_older_than_retired_script_removal() {
        let source = repository();
        add_and_commit(
            source.path(),
            "tests/release/version_consistency.sh",
            b"#!/bin/sh\nprintf retired\n",
        );
        let legacy_base = head(source.path());
        git(
            source.path(),
            &["rm", "tests/release/version_consistency.sh"],
        );
        git(
            source.path(),
            &["commit", "-qm", "retire version consistency script"],
        );
        let policy_baseline = head(source.path());

        let workflow_copy = tempfile::tempdir().expect("workflow checkout directory");
        git(
            source.path(),
            &[
                "worktree",
                "add",
                "--detach",
                workflow_copy.path().to_str().expect("workflow path"),
                &policy_baseline,
            ],
        );
        assert!(
            !workflow_copy
                .path()
                .join("tests/release/version_consistency.sh")
                .exists()
        );

        add_and_commit(
            source.path(),
            "docs/release-guide.md",
            b"Release instructions\n",
        );
        add_and_commit(source.path(), "tests/fixtures/release-input.json", b"{}\n");
        assert!(reject_new_scripts(source.path(), &policy_baseline, &head(source.path())).is_ok());

        add_and_commit(
            source.path(),
            "tests/release/version_consistency.sh",
            b"#!/bin/sh\nprintf restored\n",
        );
        let error = reject_new_scripts(source.path(), &policy_baseline, &head(source.path()))
            .expect_err("selected release source must not restore a retired script");
        assert!(format!("{error:#}").contains("tests/release/version_consistency.sh"));

        let error = reject_new_scripts(source.path(), &policy_baseline, &legacy_base)
            .expect_err("release sources older than policy baseline must fail closed");
        assert!(format!("{error:#}").contains("ancestor"));
    }
}
