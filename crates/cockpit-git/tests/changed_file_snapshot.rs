use cockpit_git::{ChangeContentState, GitRepository, MAX_CHANGE_TEXT_BYTES};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn changed_file_stream_keeps_full_identity_and_bounded_text() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["config", "user.name", "Source fixture"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    fs::write(root.join("later-deleted.txt"), "deleted\n").unwrap();
    git(root, &["add", "later-deleted.txt"]);
    git(root, &["commit", "-qm", "baseline"]);
    let at_limit = vec![b'a'; MAX_CHANGE_TEXT_BYTES];
    let large = vec![b'b'; 8 * 1024 * 1024];
    let fixture: [(&str, &[u8], ChangeContentState); 6] = [
        ("binary.txt", b"ascii\0data", ChangeContentState::Binary),
        ("empty.txt", b"", ChangeContentState::Text),
        ("invalid.txt", b"\xff", ChangeContentState::Binary),
        ("just-enough.txt", &at_limit, ChangeContentState::Text),
        ("large.txt", &large, ChangeContentState::TooLarge),
        (
            "small.txt",
            "日本語\r\n\t".as_bytes(),
            ChangeContentState::Text,
        ),
    ];
    for (path, bytes, _) in &fixture {
        fs::write(root.join(path), bytes).unwrap();
    }
    let repository = GitRepository::discover(root).unwrap();
    let snapshot = repository.snapshot().unwrap();
    let count: u64 = fixture.iter().map(|(_, bytes, _)| bytes.len() as u64).sum();
    assert_eq!(snapshot.files_read, fixture.len());
    assert_eq!(snapshot.files_hashed, fixture.len());
    assert_eq!(snapshot.bytes_read, count);
    assert_eq!(snapshot.bytes_hashed, count);
    let mut expected = Sha256::new();
    for (path, _, _) in &fixture {
        expected.update(path.as_bytes());
        expected.update(b"\0added\0");
    }
    for (path, bytes, _) in &fixture {
        expected.update(path.as_bytes());
        expected.update(b"\0");
        expected.update(bytes);
    }
    assert_eq!(
        snapshot.diff_digest,
        format!("sha256:{:x}", expected.finalize())
    );
    let compare = repository
        .snapshot_against(snapshot.head.as_deref().unwrap())
        .unwrap();
    for evidence in [snapshot.change_evidence, compare.change_evidence] {
        for (path, bytes, state) in &fixture {
            let change = evidence.iter().find(|change| change.path == *path).unwrap();
            assert_eq!(&change.content_state, state, "{path}");
            assert_eq!(
                change.after_text.as_deref(),
                (*state == ChangeContentState::Text).then(|| std::str::from_utf8(bytes).unwrap()),
                "{path}",
            );
        }
    }
    fs::remove_file(root.join("later-deleted.txt")).unwrap();
    let deleted = repository.snapshot().unwrap();
    assert_eq!(deleted.files_read, fixture.len());
    assert_eq!(deleted.bytes_hashed, count);
    let from = repository
        .snapshot_against(deleted.head.as_deref().unwrap())
        .unwrap();
    for evidence in [&deleted.change_evidence, &from.change_evidence] {
        let missing = evidence
            .iter()
            .find(|change| change.path == "later-deleted.txt")
            .unwrap();
        assert_eq!(missing.content_state, ChangeContentState::Deleted);
        assert!(missing.after_text.is_none());
    }
}
