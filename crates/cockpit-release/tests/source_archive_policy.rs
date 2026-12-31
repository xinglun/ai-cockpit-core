use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use cockpit_release::archive::{inspect_source_archive, inspect_source_archive_with_guide};
use tar::{Builder, EntryType, Header};

fn source_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn run_git(root: &Path, args: &[&str]) -> Output {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn write_fixture(root: &Path, path: &str, bytes: &[u8]) {
    let destination = root.join(path);
    fs::create_dir_all(destination.parent().unwrap()).unwrap();
    fs::write(destination, bytes).unwrap();
}

fn synthetic_git_source() -> tempfile::TempDir {
    let repo = tempfile::tempdir().unwrap();
    let policy_root = source_root();
    fs::copy(
        policy_root.join(".gitattributes"),
        repo.path().join(".gitattributes"),
    )
    .unwrap();
    fs::copy(
        policy_root.join(".gitignore"),
        repo.path().join(".gitignore"),
    )
    .unwrap();
    write_fixture(repo.path(), "Cargo.toml", b"[workspace]\n");
    write_fixture(repo.path(), "Cargo.lock", b"version = 4\n");
    write_fixture(repo.path(), "LICENSE", b"MIT License\n");
    write_fixture(repo.path(), "README.md", b"synthetic project\n");
    write_fixture(repo.path(), "AGENTS.md", b"contributor guide\n");
    write_fixture(repo.path(), ".ai/README.md", b"repository agent guide\n");
    write_fixture(
        repo.path(),
        "crates/cockpit-cli/Cargo.toml",
        b"[package]\nname = \"synthetic-cli\"\n",
    );
    write_fixture(repo.path(), "docs/guide.md", b"documentation\n");
    write_fixture(
        repo.path(),
        "tests/evidence/observation.json",
        b"{\"sample\":true}\n",
    );
    write_fixture(repo.path(), "config/example.toml", b"enabled = true\n");
    write_fixture(
        repo.path(),
        "tests/fixtures/reference.json",
        b"{\"kind\":\"synthetic\"}\n",
    );
    write_fixture(
        repo.path(),
        ".ai/work-items/archive/WI-SYNTHETIC-ARCHIVE-001.json",
        b"synthetic history\n",
    );
    write_fixture(repo.path(), ".worktrees/checkout/marker", b"synthetic\n");
    write_fixture(repo.path(), "dist/release-marker", b"synthetic\n");
    write_fixture(repo.path(), "target/debug/build-marker", b"synthetic\n");
    run_git(repo.path(), &["init", "-q"]);
    run_git(repo.path(), &["config", "user.name", "Synthetic"]);
    run_git(
        repo.path(),
        &["config", "user.email", "synthetic@example.invalid"],
    );
    run_git(repo.path(), &["add", "--force", "--all"]);
    run_git(repo.path(), &["commit", "-qm", "synthetic source"]);
    repo
}

fn write_git_archive(repo: &Path, archive_path: &Path) -> String {
    let head = String::from_utf8(run_git(repo, &["rev-parse", "HEAD"]).stdout).unwrap();
    let output = run_git(repo, &["archive", "--format=tar", head.trim()]);
    fs::write(archive_path, output.stdout).unwrap();
    head
}

fn pinned_members(repo: &Path, archive: &Path, head: &str) -> Vec<String> {
    let listing = run_git(repo, &["ls-tree", head.trim(), "--", ".ai/README.md"]).stdout;
    let line = std::str::from_utf8(&listing).unwrap();
    let blob = line
        .strip_prefix("100644 blob ")
        .unwrap()
        .strip_suffix("\t.ai/README.md\n")
        .unwrap();
    let guide = run_git(repo, &["cat-file", "blob", blob]).stdout;
    assert!(!guide.is_empty());
    assert!(inspect_source_archive(archive).is_err());
    let inspected = inspect_source_archive_with_guide(archive, &guide).unwrap();
    assert_eq!(
        inspected
            .members
            .iter()
            .filter(|p| p.starts_with(".ai/") || *p == ".ai")
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [".ai/README.md"]
    );
    inspected.members
}

// Compare the inspected export with the pinned tree, without extracting the tar.
// Root export exclusions say nothing about the editorial role of a document.
fn assert_source_projection(repo: &Path, archive: &Path, head: &str, members: &[String]) {
    use std::{
        collections::BTreeMap,
        io::{BufRead, BufReader, Read, Write},
        process::Stdio,
    };

    let listing = run_git(repo, &["ls-tree", "-r", "-z", head.trim()]).stdout;
    let mut expected = BTreeMap::new();
    for item in std::str::from_utf8(&listing)
        .unwrap()
        .split_terminator('\0')
    {
        let (info, name) = item.split_once('\t').unwrap();
        if name == ".ai/README.md" {
            assert!(info.starts_with("100644 blob "));
        } else if matches!(
            name.split('/').next(),
            Some(".ai" | ".worktrees" | "dist" | "target")
        ) {
            continue;
        }
        let (kind, id) = info.rsplit_once(' ').unwrap();
        assert!(matches!(kind, "100644 blob" | "100755 blob"), "{name}");
        assert!(expected.insert(name, id).is_none(), "{name}");
    }
    assert_eq!(members.len(), expected.len());
    assert!(
        members
            .iter()
            .all(|path| expected.contains_key(path.as_str()))
    );

    // One request at a time keeps both pipes bounded even for large trees.
    let mut git = Command::new("git")
        .current_dir(repo)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = git.stdin.take().unwrap();
    let mut output = BufReader::new(git.stdout.take().unwrap());
    let mut tar = tar::Archive::new(fs::File::open(archive).unwrap());
    for entry in tar.entries().unwrap() {
        let mut entry = entry.unwrap();
        let kind = entry.header().entry_type();
        if kind.is_dir() || kind.is_pax_global_extensions() {
            continue;
        }
        assert!(kind.is_file());
        let path = entry.path().unwrap().into_owned();
        let name = path.to_str().unwrap();
        let id = expected
            .remove(name)
            .unwrap_or_else(|| panic!("unexpected member {name}"));
        writeln!(input, "{id}").unwrap();
        let mut header = String::new();
        output.read_line(&mut header).unwrap();
        assert_eq!(header, format!("{id} blob {}\n", entry.size()), "{name}");
        let mut actual = [0_u8; 16384];
        let mut source = [0_u8; 16384];
        loop {
            let n = entry.read(&mut actual).unwrap();
            if n == 0 {
                break;
            }
            output.read_exact(&mut source[..n]).unwrap();
            assert!(
                actual[..n] == source[..n],
                "archive content differs for {name}"
            );
        }
        let mut separator = [0];
        output.read_exact(&mut separator).unwrap();
        assert_eq!(separator, [b'\n']);
    }
    drop(input);
    assert!(git.wait().unwrap().success());
    assert!(
        expected.is_empty(),
        "missing member {:?}",
        expected.keys().next()
    );
    assert_eq!(
        run_git(repo, &["rev-parse", "HEAD"]).stdout,
        head.as_bytes()
    );
}

fn write_tar_member(
    path: &Path,
    member: &str,
    kind: EntryType,
    link_target: Option<&str>,
    bytes: &[u8],
) {
    let file = fs::File::create(path).unwrap();
    let mut builder = Builder::new(file);
    let mut header = Header::new_gnu();
    header.set_entry_type(kind);
    header.set_size(bytes.len() as u64);
    header.set_mode(0o644);
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(0);
    let name = member.as_bytes();
    assert!(name.len() < 100);
    header.as_mut_bytes()[..100].fill(0);
    header.as_mut_bytes()[..name.len()].copy_from_slice(name);
    if let Some(target) = link_target {
        header.set_link_name(target).unwrap();
    }
    header.set_cksum();
    builder.append(&header, Cursor::new(bytes)).unwrap();
    builder.finish().unwrap();
}

#[test]
fn source_archive_policy_keeps_required_source_and_excludes_root_generated_content() {
    let repo = synthetic_git_source();
    let attributes = fs::symlink_metadata(source_root().join(".gitattributes")).unwrap();
    assert!(attributes.file_type().is_file());
    assert!(!attributes.file_type().is_symlink());
    let attribute_text = fs::read_to_string(source_root().join(".gitattributes")).unwrap();
    for line in [
        "/.ai/** export-ignore",
        "/.ai/README.md -export-ignore",
        "/.worktrees export-ignore",
        "/dist export-ignore",
        "/target export-ignore",
    ] {
        assert!(attribute_text.lines().any(|candidate| candidate == line));
    }
    let ignore_text = fs::read_to_string(source_root().join(".gitignore")).unwrap();
    for line in ["/dist/", "/.worktrees/", "__pycache__/", "*.pyc"] {
        assert!(ignore_text.lines().any(|candidate| candidate == line));
    }
    let archive_dir = tempfile::tempdir().unwrap();
    let archive_path = archive_dir.path().join("source.tar");
    let status_before = run_git(repo.path(), &["status", "--porcelain"]).stdout;
    assert!(status_before.is_empty());
    let head = write_git_archive(repo.path(), &archive_path);
    let status_after = run_git(repo.path(), &["status", "--porcelain"]).stdout;
    assert_eq!(status_after, status_before);
    let members = pinned_members(repo.path(), &archive_path, &head);
    assert_source_projection(repo.path(), &archive_path, &head, &members);
    for required in [
        "Cargo.toml",
        "Cargo.lock",
        "LICENSE",
        "crates/cockpit-cli/Cargo.toml",
        "README.md",
        "AGENTS.md",
        "docs/guide.md",
        "config/example.toml",
        "tests/fixtures/reference.json",
    ] {
        assert!(members.iter().any(|member| member == required));
    }
    for excluded in [".git", ".worktrees", "dist", "target"] {
        assert!(
            !members
                .iter()
                .any(|member| member == excluded || member.starts_with(&format!("{excluded}/")))
        );
    }
}

#[test]
fn source_archive_rejects_nested_governance_history_and_build_artifacts() {
    let rejected = [
        "tests/fixtures/.ai/work-items/archive/WI-SYNTHETIC-ARCHIVE-001.json",
        "tests/fixtures/.git/config",
        "crates/example/target/debug/artifact",
        "docs/dist/generated.tar",
        "tests/fixtures/work-items/history/WI-SYNTHETIC-ARCHIVE-002.json",
        "tests/fixtures/WI-99999999.json",
        "tests/fixtures/__pycache__/module.pyc",
        "crates/example/build/output.rlib",
    ];
    for (index, member) in rejected.iter().enumerate() {
        let directory = tempfile::tempdir().unwrap();
        let archive_path = directory.path().join(format!("bad-{index}.tar"));
        write_tar_member(
            &archive_path,
            member,
            EntryType::Regular,
            None,
            b"synthetic fixture",
        );
        let error = inspect_source_archive(&archive_path)
            .expect_err("nested governance, history, and build artifacts must fail closed");
        assert!(error.to_string().contains("source archive"));
    }
}

#[test]
fn source_archive_rejects_unsafe_member_paths() {
    for (index, member) in [
        "../outside",
        "/absolute/path",
        "C:/outside",
        "folder\\outside",
    ]
    .iter()
    .enumerate()
    {
        let directory = tempfile::tempdir().unwrap();
        let archive_path = directory.path().join(format!("unsafe-{index}.tar"));
        write_tar_member(
            &archive_path,
            member,
            EntryType::Regular,
            None,
            b"synthetic fixture",
        );
        let error = inspect_source_archive(&archive_path)
            .expect_err("absolute and parent paths must fail closed");
        assert!(error.to_string().contains("source archive"));
    }
}

#[test]
fn source_archive_rejects_effective_pax_paths() {
    let directory = tempfile::tempdir().unwrap();
    let archive_path = directory.path().join("pax-path.tar");
    let file = fs::File::create(&archive_path).unwrap();
    let mut builder = Builder::new(file);
    let member = "tests/fixtures/.ai/work-items/archive/WI-SYNTHETIC-ARCHIVE-003.json";
    let body = format!(" path={member}\n");
    let mut length = body.len() + 1;
    loop {
        let next = body.len() + length.to_string().len();
        if next == length {
            break;
        }
        length = next;
    }
    let pax = format!("{length}{body}").into_bytes();
    let mut extension = Header::new_gnu();
    extension.set_entry_type(EntryType::XHeader);
    extension.set_size(pax.len() as u64);
    extension.set_mode(0o644);
    extension.set_uid(0);
    extension.set_gid(0);
    extension.set_mtime(0);
    extension.set_path("PaxHeaders.0/member").unwrap();
    extension.set_cksum();
    builder.append(&extension, Cursor::new(pax)).unwrap();
    let mut regular = Header::new_gnu();
    regular.set_entry_type(EntryType::Regular);
    regular.set_size(0);
    regular.set_mode(0o644);
    regular.set_uid(0);
    regular.set_gid(0);
    regular.set_mtime(0);
    regular.set_path("safe.txt").unwrap();
    regular.set_cksum();
    builder.append(&regular, Cursor::new(b"")).unwrap();
    builder.finish().unwrap();
    let error = inspect_source_archive(&archive_path)
        .expect_err("PAX path overrides must be inspected as effective names");
    assert!(error.to_string().contains("source archive"));
}

#[test]
fn source_archive_rejects_links_and_special_members() {
    for (index, kind, target) in [
        (0, EntryType::Symlink, Some("target")),
        (1, EntryType::Link, Some("target")),
        (2, EntryType::Fifo, None),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let archive_path = directory.path().join(format!("special-{index}.tar"));
        write_tar_member(&archive_path, "tests/fixtures/member", kind, target, b"");
        let error = inspect_source_archive(&archive_path)
            .expect_err("links and special filesystem members must fail closed");
        assert!(error.to_string().contains("source archive"));
    }
}

#[test]
fn shared_gate_manifest_routes_source_archive_to_rust_test() {
    let bytes = fs::read(source_root().join("tests/ci/repository_gate_manifest.json")).unwrap();
    let manifest: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let gate = manifest["gates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|gate| gate["id"] == "release_source_archive")
        .unwrap();
    assert_eq!(
        gate["command"],
        serde_json::json!([
            "cargo",
            "test",
            "--locked",
            "-p",
            "cockpit-release",
            "--test",
            "source_archive_policy",
            "--",
            "--test-threads=1"
        ])
    );
    assert_eq!(gate["category"], "release");
    assert_eq!(
        gate["dependsOn"],
        serde_json::json!(["ci_repository_prechecks"])
    );
    assert!(gate.get("minimumProfile").is_none());
    assert_eq!(gate["impactInputs"], serde_json::json!(["**"]));
}

#[test]
fn actual_repository_archive_preserves_source_archive_shell_assertions() {
    let repository = source_root();
    let status_before = run_git(&repository, &["status", "--porcelain"]).stdout;
    let archive_dir = tempfile::tempdir().unwrap();
    let archive_path = archive_dir.path().join("source.tar");
    let head = write_git_archive(&repository, &archive_path);
    let members = pinned_members(&repository, &archive_path, &head);
    assert_source_projection(&repository, &archive_path, &head, &members);
    for required in [
        "Cargo.toml",
        "Cargo.lock",
        "LICENSE",
        "crates/cockpit-cli/Cargo.toml",
    ] {
        assert!(members.iter().any(|member| member == required));
    }
    for excluded in [".worktrees", "dist", "target"] {
        assert!(
            !members
                .iter()
                .any(|member| member == excluded || member.starts_with(&format!("{excluded}/")))
        );
    }
    assert_eq!(
        run_git(&repository, &["status", "--porcelain"]).stdout,
        status_before
    );
}
