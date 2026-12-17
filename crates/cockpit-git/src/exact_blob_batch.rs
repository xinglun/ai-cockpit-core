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

pub fn read_verified_exact_blob_with_git(
    trusted_git: &Path,
    repository: &Path,
    oid: &str,
    size: usize,
    timeout: Duration,
) -> Result<Vec<u8>, GitError> {
    if !trusted_git.is_absolute() || !repository.is_absolute() {
        return Err(GitError::Command(
            "exact Git blob requires absolute paths".into(),
        ));
    }
    let started = Instant::now();
    let request = [(oid, size)];
    frame_bytes_limit(&request)?;
    let mut batch = owned_exact_git_command(trusted_git, repository);
    batch.args(["cat-file", "--batch"]);
    let blobs = read_exact_blobs_with_command(batch, &request, timeout)?;
    let [bytes]: [Vec<u8>; 1] = blobs
        .try_into()
        .map_err(|_| GitError::Command("exact Git blob returned wrong object count".into()))?;

    let prepare_error =
        |error| GitError::Command(format!("could not prepare Git blob verification: {error}"));
    let mut payload = tempfile::tempfile().map_err(prepare_error)?;
    payload.write_all(&bytes).map_err(prepare_error)?;
    payload.rewind().map_err(prepare_error)?;
    let remaining = timeout
        .checked_sub(started.elapsed())
        .filter(|remaining| !remaining.is_zero())
        .ok_or_else(|| GitError::CommandTimeout {
            timeout_ms: u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX),
        })?;
    let mut hash = owned_exact_git_command(trusted_git, repository);
    hash.args(["hash-object", "--stdin"]);
    let actual = bounded_process_output_with_input_file(hash, payload, oid.len() + 2, remaining)?;
    let expected = format!("{oid}\n");
    let expected_crlf = format!("{oid}\r\n");
    if !actual.success
        || !actual.stderr.is_empty()
        || (actual.stdout != expected.as_bytes() && actual.stdout != expected_crlf.as_bytes())
    {
        return Err(GitError::Command(
            "exact Git blob content identity mismatch".into(),
        ));
    }
    Ok(bytes)
}

fn owned_exact_git_command(trusted_git: &Path, repository: &Path) -> std::process::Command {
    let mut command = std::process::Command::new(trusted_git);
    command
        .env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .args([
            "--no-optional-locks",
            "--no-replace-objects",
            "-c",
            "core.fsmonitor=false",
            "-C",
        ])
        .arg(repository);
    #[cfg(windows)]
    if let Some(system_root) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", system_root);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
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
    fn scoped_exact_blob_transports_real_manifest_size_without_global_capture_changes() {
        fn git(root: &Path, args: &[&str]) -> std::process::Output {
            let output = std::process::Command::new("git")
                .arg("-C")
                .arg(root)
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{args:?}: {:?}", output.stderr);
            output
        }
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let search = std::env::var_os("PATH").unwrap();
        let trusted_git = std::env::split_paths(&search)
            .filter(|root| root.is_absolute())
            .map(|root| root.join(format!("git{}", std::env::consts::EXE_SUFFIX)))
            .find(|program| program.is_file())
            .unwrap()
            .canonicalize()
            .unwrap();
        git(&root, &["init", "--quiet"]);
        let bytes = vec![b'0'; 360_193];
        std::fs::write(root.join("manifest"), &bytes).unwrap();
        let terminal = git(&root, &["hash-object", "-w", "--no-filters", "manifest"]);
        let oid = std::str::from_utf8(&terminal.stdout).unwrap().trim();
        let deadline = Duration::from_secs(10);
        assert_eq!(
            read_verified_exact_blob_with_git(&trusted_git, &root, oid, bytes.len(), deadline)
                .unwrap(),
            bytes
        );
        assert!(
            read_verified_exact_blob_with_git(&trusted_git, &root, oid, bytes.len() - 1, deadline)
                .is_err()
        );
        assert!(
            read_verified_exact_blob_with_git(
                &trusted_git,
                &root,
                oid,
                MAX_EXACT_BLOB_BYTES + 1,
                deadline
            )
            .is_err()
        );
        assert!(
            read_verified_exact_blob_with_git(Path::new("git"), &root, oid, bytes.len(), deadline)
                .is_err()
        );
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
