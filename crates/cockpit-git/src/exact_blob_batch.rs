use super::{
    GitError, bounded_process_output_with_input_file, observation_command,
    with_read_only_observation,
};
use std::io::{Seek, Write};
use std::path::Path;
use std::time::{Duration, Instant};

pub const MAX_EXACT_BLOB_BATCH_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_EXACT_BLOB_BATCH_OBJECTS: usize = 128;
pub const MAX_EXACT_BLOB_BYTES: usize = 4 * 1024 * 1024;

pub fn read_exact_blobs_bounded(
    repository: &Path,
    expected: &[(&str, usize)],
    timeout: Duration,
) -> Result<Vec<Vec<u8>>, GitError> {
    let mut command = with_read_only_observation(observation_command);
    command
        .args(["--no-replace-objects", "-C"])
        .arg(repository)
        .args(["cat-file", "--batch"]);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    read_exact_blobs_with_command(command, expected, timeout)
}

pub(super) fn read_exact_blobs_with_command(
    command: std::process::Command,
    expected: &[(&str, usize)],
    timeout: Duration,
) -> Result<Vec<Vec<u8>>, GitError> {
    let started = Instant::now();
    let max_output = frame_bytes_limit(expected)?;
    let remaining = || {
        timeout
            .checked_sub(started.elapsed())
            .filter(|left| !left.is_zero())
            .ok_or_else(|| GitError::CommandTimeout {
                timeout_ms: u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX),
            })
    };
    remaining()?;
    if expected.is_empty() {
        return Ok(Vec::new());
    }
    let temporary_input_error =
        |error| GitError::Command(format!("could not prepare Git blob batch input: {error}"));
    let mut requests = tempfile::tempfile().map_err(temporary_input_error)?;
    for (oid, _) in expected {
        writeln!(requests, "{oid}").map_err(temporary_input_error)?;
    }
    requests.rewind().map_err(temporary_input_error)?;

    let output =
        bounded_process_output_with_input_file(command, requests, max_output, remaining()?)?;
    if !output.success {
        return Err(GitError::Command("Git blob batch command failed".into()));
    }
    let blobs = parse_exact_frames(&output.stdout, expected)?;
    remaining()?;
    Ok(blobs)
}

fn frame_bytes_limit(expected: &[(&str, usize)]) -> Result<usize, GitError> {
    if expected.len() > MAX_EXACT_BLOB_BATCH_OBJECTS {
        return Err(GitError::Command(
            "Git blob batch has too many objects".into(),
        ));
    }
    let mut payload_bytes = 0;
    let mut frame_bytes = 0;
    for (oid, size) in expected {
        if !matches!(oid.len(), 40 | 64)
            || !oid
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(GitError::Command(
                "Git blob batch requires a full lowercase object ID".into(),
            ));
        }
        if *size > MAX_EXACT_BLOB_BYTES {
            return Err(GitError::OutputLimitExceeded {
                limit: MAX_EXACT_BLOB_BYTES,
            });
        }
        payload_bytes += size;
        if payload_bytes > MAX_EXACT_BLOB_BATCH_BYTES {
            return Err(GitError::OutputLimitExceeded {
                limit: MAX_EXACT_BLOB_BATCH_BYTES,
            });
        }
        frame_bytes += header(oid, *size).len() + 1;
    }
    Ok(payload_bytes + frame_bytes)
}

fn header(oid: &str, size: usize) -> String {
    format!("{oid} blob {size}\n")
}

fn parse_exact_frames(
    mut bytes: &[u8],
    expected: &[(&str, usize)],
) -> Result<Vec<Vec<u8>>, GitError> {
    let mut blobs = Vec::with_capacity(expected.len());
    for (index, (oid, size)) in expected.iter().enumerate() {
        let invalid = || {
            GitError::Command(format!(
                "Git blob batch has an invalid frame at index {index}"
            ))
        };
        let payload = bytes
            .strip_prefix(header(oid, *size).as_bytes())
            .ok_or_else(invalid)?;
        let (blob, suffix) = payload.split_at_checked(*size).ok_or_else(invalid)?;
        bytes = suffix.strip_prefix(b"\n").ok_or_else(invalid)?;
        blobs.push(blob.to_vec());
    }
    if !bytes.is_empty() {
        return Err(GitError::Command(
            "Git blob batch has trailing output".into(),
        ));
    }
    Ok(blobs)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: &str = "1111111111111111111111111111111111111111";
    const SECOND: &str = "2222222222222222222222222222222222222222";

    #[test]
    fn exact_blob_frames_reject_noncanonical_mismatched_incomplete_or_extra_data() {
        let first = format!("{FIRST} blob 2\n");
        let second = format!("{SECOND} blob 0\n\n");
        let complete = [first.as_bytes(), b"\0\n\n", second.as_bytes()].concat();
        let specification = [(FIRST, 2), (SECOND, 0)];
        assert_eq!(
            parse_exact_frames(&complete, &specification).unwrap(),
            [b"\0\n".to_vec(), vec![]]
        );
        for wire in [
            format!("{FIRST} missing\n").into_bytes(),
            [second.as_bytes(), &complete].concat(),
            complete[..complete.len() - 1].to_vec(),
            [complete.as_slice(), second.as_bytes()].concat(),
            format!("{FIRST} tree 2\nAB\n{second}").into_bytes(),
            format!("{FIRST} blob 02\nAB\n{second}").into_bytes(),
            format!("{FIRST} blob 1\nA\n{second}").into_bytes(),
            format!("{FIRST} blob 2\nABX{second}").into_bytes(),
            format!("{FIRST} blob 2 \nAB\n{second}").into_bytes(),
            format!("{FIRST} blob 2\nAB\n").into_bytes(),
        ] {
            assert!(
                parse_exact_frames(&wire, &specification).is_err(),
                "{wire:?}"
            );
        }
        assert!(parse_exact_frames(b"extra", &[]).is_err());
    }

    #[test]
    fn exact_blob_batch_checks_all_limits_before_opening_the_repository() {
        for invalid in [
            "HEAD",
            "123",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n",
            "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        ] {
            assert!(frame_bytes_limit(&[(invalid, 0)]).is_err());
        }
        assert!(frame_bytes_limit(&[(FIRST, usize::MAX)]).is_err());
        assert!(frame_bytes_limit(&[(FIRST, 0); MAX_EXACT_BLOB_BATCH_OBJECTS + 1]).is_err());
        assert!(frame_bytes_limit(&[(FIRST, MAX_EXACT_BLOB_BYTES); 2]).is_ok());
        assert!(
            frame_bytes_limit(&[
                (FIRST, MAX_EXACT_BLOB_BYTES),
                (SECOND, MAX_EXACT_BLOB_BYTES),
                (FIRST, 1)
            ])
            .is_err()
        );
        assert!(matches!(
            read_exact_blobs_bounded(Path::new("unused"), &[(FIRST, 0)], Duration::ZERO),
            Err(GitError::CommandTimeout { timeout_ms: 0 })
        ));
    }

    #[test]
    fn exact_blob_batch_reads_raw_committed_bytes_and_ignores_git_replacements() {
        fn git(root: &Path, args: &[&str]) -> Vec<u8> {
            let output = observation_command()
                .arg("-C")
                .arg(root)
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{args:?}: {:?}", output.stderr);
            output.stdout
        }
        fn text(bytes: Vec<u8>) -> String {
            String::from_utf8(bytes).unwrap().trim_end().to_owned()
        }
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let original = b"a\0\xff\nline\n";
        let replacement = b"replacement";
        std::fs::write(root.join("raw"), original).unwrap();
        std::fs::write(root.join("empty"), b"").unwrap();
        std::fs::write(root.join("replacement"), replacement).unwrap();
        git(root, &["init", "--quiet"]);
        git(
            root,
            &[
                "-c",
                "core.autocrlf=false",
                "add",
                "--",
                "raw",
                "empty",
                "replacement",
            ],
        );
        git(
            root,
            &[
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "user.name=fixture",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--quiet",
                "--no-verify",
                "-m",
                "raw blob fixture",
            ],
        );
        let raw = text(git(root, &["rev-parse", "HEAD:raw"]));
        let empty = text(git(root, &["rev-parse", "HEAD:empty"]));
        let replaced = text(git(root, &["rev-parse", "HEAD:replacement"]));
        git(root, &["replace", &raw, &replaced]);
        assert_eq!(git(root, &["cat-file", "blob", &raw]), replacement);
        let deadline = Duration::from_secs(20);
        let expected = [
            (&raw[..], original.len()),
            (&empty[..], 0),
            (&raw[..], original.len()),
        ];
        let observed = read_exact_blobs_bounded(root, &expected, deadline).unwrap();
        assert_eq!(observed, [original.to_vec(), Vec::new(), original.to_vec()]);
        let repository = super::super::GitRepository::discover(root).unwrap();
        assert_eq!(
            observed[0],
            repository
                .blob_bounded(&raw, original.len())
                .unwrap()
                .stdout
        );
        assert!(read_exact_blobs_bounded(root, &[(&raw, original.len() - 1)], deadline).is_err());
        let commit = text(git(root, &["rev-parse", "HEAD"]));
        let size: usize = text(git(root, &["cat-file", "-s", &commit]))
            .parse()
            .unwrap();
        assert!(read_exact_blobs_bounded(root, &[(&commit, size)], deadline).is_err());
        assert!(read_exact_blobs_bounded(root, &[(FIRST, 0)], deadline).is_err());
        assert!(read_exact_blobs_bounded(&root.join("absent"), &[(FIRST, 0)], deadline).is_err());
    }
}
