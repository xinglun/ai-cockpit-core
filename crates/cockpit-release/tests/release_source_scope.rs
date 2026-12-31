use cockpit_release::manifest::{
    ArtifactRecord, FileRecord, ReleaseManifest,
    source_scope::{SourceExpectation, SourceProjection},
};
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Command, Stdio},
};

fn record(name: &str, bytes: &[u8]) -> FileRecord {
    FileRecord {
        filename: name.to_owned(),
        bytes: bytes.len() as u64,
        sha256: hex::encode(Sha256::digest(bytes)),
    }
}

fn release(root: &Path, commit: &str, lock: &str) -> ReleaseManifest {
    let object = format!("{commit}:tests/ci/release-platform-profile.json");
    let profile: serde_json::Value =
        serde_json::from_slice(&git(root, &["show", &object])).unwrap();
    let version = "2.0.1";
    let tag = format!("v{version}");
    let mut artifacts: Vec<_> = profile["current"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            let target = p["target"].as_str().unwrap();
            let base = format!("ai-cockpit-{tag}-{target}");
            let extension = p["extension"].as_str().unwrap();
            let archive = record(&format!("{base}.{extension}"), b"platform");
            ArtifactRecord {
                target: target.into(),
                os: p["os"].as_str().unwrap().into(),
                architecture: p["architecture"].as_str().unwrap().into(),
                runner_image: p["runnerImage"].as_str().unwrap().into(),
                provenance_subject: archive.filename.clone(),
                archive,
                sbom: record(&format!("{base}.spdx.json"), b"sbom"),
            }
        })
        .collect();
    artifacts.sort_by(|a, b| a.target.cmp(&b.target));
    ReleaseManifest {
        schema_version: 2,
        product: "ai-cockpit".into(),
        package: "cockpit-cli".into(),
        version: version.into(),
        tag,
        commit: commit.into(),
        cargo_lock_sha256: lock.into(),
        artifacts,
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct WireScope<'a> {
    tree: &'a str,
    archive_bytes: u64,
    archive_sha256: &'a str,
    members_sha256: String,
    engineering_documents: &'a [FileRecord],
    structural_evidence: &'a [FileRecord],
}

fn git(root: &Path, args: &[&str]) -> Vec<u8> {
    let result = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    result.stdout
}

fn git_records(root: &Path, commit: &str) -> Vec<FileRecord> {
    let listing = git(root, &["ls-tree", "-rz", commit]);
    let mut git = Command::new("git")
        .current_dir(root)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = git.stdin.take().unwrap();
    let mut output = BufReader::new(git.stdout.take().unwrap());
    let mut members = Vec::new();
    for line in std::str::from_utf8(&listing)
        .unwrap()
        .split_terminator('\0')
    {
        let (meta, path) = line.split_once('\t').unwrap();
        if path == ".ai/README.md" {
            assert!(meta.starts_with("100644 blob "));
        } else if matches!(
            path.split('/').next(),
            Some(".ai" | ".worktrees" | "dist" | "target")
        ) {
            continue;
        }
        let (kind, id) = meta.rsplit_once(' ').unwrap();
        assert!(matches!(kind, "100644 blob" | "100755 blob"));
        writeln!(input, "{id}").unwrap();
        let mut header = String::new();
        output.read_line(&mut header).unwrap();
        let n = header
            .trim_end()
            .strip_prefix(&format!("{id} blob "))
            .unwrap()
            .parse::<usize>()
            .unwrap();
        let mut data = vec![0; n];
        output.read_exact(&mut data).unwrap();
        let mut end = [0];
        output.read_exact(&mut end).unwrap();
        assert_eq!(end, [b'\n']);
        members.push(record(path, &data));
    }
    drop(input);
    assert!(git.wait().unwrap().success());
    members.sort_by(|a, b| a.filename.cmp(&b.filename));
    members
}

#[test]
fn committed_projection_matches_in_memory_source_archive() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let head = git(&root, &["rev-parse", "HEAD"]);
    let commit = std::str::from_utf8(&head).unwrap().trim();
    let tree = git(&root, &["rev-parse", &format!("{commit}^{{tree}}")]);
    let tree = std::str::from_utf8(&tree).unwrap().trim();
    let members = git_records(&root, commit);
    let archive = git(&root, &["archive", "--format=tar", commit]);
    let mut observed = Vec::new();
    for entry in tar::Archive::new(&archive[..]).entries().unwrap() {
        let mut entry = entry.unwrap();
        let kind = entry.header().entry_type();
        if kind.is_dir() || kind.is_pax_global_extensions() {
            continue;
        }
        assert!(kind.is_file());
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        assert_eq!(data.len() as u64, entry.size());
        observed.push(record(entry.path().unwrap().to_str().unwrap(), &data));
    }
    observed.sort_by(|a, b| a.filename.cmp(&b.filename));
    let find = |path: &str| members.iter().find(|r| r.filename == path).unwrap();
    let release = release(&root, commit, &find("Cargo.lock").sha256);
    let sample_documents = [find(".ai/README.md").clone(), find("Cargo.toml").clone()];
    let sample_evidence = [find("Cargo.lock").clone()];
    let projection = SourceProjection {
        commit,
        tree,
        members: &members,
        engineering_documents: &sample_documents,
        structural_evidence: &sample_evidence,
    };
    let expected = SourceExpectation {
        release: &release,
        projection,
        archive_bytes: archive.len() as u64,
        archive_sha256: &record("source", &archive).sha256,
    };
    let mut v4 = release.clone();
    v4.schema_version = 4;
    let mut bytes = v4.canonical_bytes().unwrap();
    assert!(bytes.ends_with(b"}\n"));
    bytes.truncate(bytes.len() - 2);
    bytes.extend_from_slice(b",\"sourceScope\":");
    bytes.extend(
        serde_json::to_vec(&WireScope {
            tree,
            archive_bytes: archive.len() as u64,
            archive_sha256: expected.archive_sha256,
            members_sha256: hex::encode(Sha256::digest(serde_json::to_vec(&members).unwrap())),
            engineering_documents: &sample_documents,
            structural_evidence: &sample_evidence,
        })
        .unwrap(),
    );
    bytes.extend_from_slice(b"}\n");
    expected
        .compare_source_scope(
            &bytes,
            &archive,
            SourceProjection {
                members: &observed,
                ..projection
            },
        )
        .unwrap();
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), head);
}
