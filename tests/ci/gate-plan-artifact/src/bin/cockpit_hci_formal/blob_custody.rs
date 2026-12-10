#[cfg(unix)]
use super::{exact_source_file, is_commit_id};
use crate::bounded_child::{ChildFailure, Deadline};
use anyhow::Result;
#[cfg(unix)]
use anyhow::ensure;
#[cfg(unix)]
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    process::Command,
};

const OPERATION: &str = "bind committed source blob batch";

#[cfg(unix)]
pub(super) fn bind_blob_command(
    command: &mut Command,
    source: &Path,
    revision: &str,
    paths: &BTreeSet<&str>,
    deadline: Deadline,
) -> Result<BTreeMap<String, String>> {
    use crate::bounded_child::{complete_observation, terminate_and_reap};
    use anyhow::Context;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        os::unix::process::CommandExt,
        process::Stdio,
        time::Duration,
    };

    ensure!(
        paths.iter().all(|path| !path.contains(['\n', '\r'])),
        "proof source path contains a line break"
    );
    if deadline.reached() {
        return Err(failure("phase_deadline", None));
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .context("start source blob batch")?;
    let input = child.stdin.take().expect("configured stdin pipe");
    let output = child.stdout.take().expect("configured stdout pipe");
    if rustix::io::ioctl_fionbio(&input, true).is_err()
        || rustix::io::ioctl_fionbio(&output, true).is_err()
    {
        return Err(failure(
            "phase_pipe_setup",
            Some(terminate_and_reap(&mut child)),
        ));
    }
    let mut input = DeadlinePipe {
        stream: input,
        deadline,
    };
    let mut output = BufReader::new(DeadlinePipe {
        stream: output,
        deadline,
    });
    let observed = (|| -> Result<BTreeMap<String, String>> {
        let mut values = BTreeMap::new();
        let mut committed = Vec::new();
        for &file in paths {
            let bytes = exact_source_file(source, file)?;
            writeln!(input, "{revision}:{file}")?;
            let mut header = String::new();
            (&mut output).take(1024).read_line(&mut header)?;
            let fields: Vec<_> = header.split_ascii_whitespace().collect();
            ensure!(
                header.ends_with('\n')
                    && matches!(fields.as_slice(), [oid, "blob", size]
                    if is_commit_id(oid) && size.parse::<usize>().ok() == Some(bytes.len())),
                "{file}: worktree and tested commit differ"
            );
            committed.resize(bytes.len(), 0);
            output.read_exact(&mut committed)?;
            let mut terminator = [0];
            output.read_exact(&mut terminator)?;
            ensure!(
                terminator == [b'\n'] && bytes == committed,
                "{file}: worktree and tested commit differ"
            );
            values.insert(
                file.to_owned(),
                format!("sha256:{:x}", Sha256::digest(bytes)),
            );
        }
        drop(input);
        let mut trailing = [0];
        ensure!(
            output.read(&mut trailing)? == 0,
            "unexpected trailing source blob response"
        );
        Ok(values)
    })();
    let values = match observed {
        Ok(values) => values,
        Err(error) => {
            let reaped = terminate_and_reap(&mut child);
            if deadline.reached() {
                return Err(failure("phase_deadline", Some(reaped)));
            }
            return Err(error);
        }
    };
    loop {
        if deadline.reached() {
            return Err(failure(
                "phase_deadline",
                Some(terminate_and_reap(&mut child)),
            ));
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if !complete_observation(true, true, !deadline.reached(), true) {
                    return Err(failure("phase_deadline", Some(true)));
                }
                ensure!(status.success(), "source blob batch failed with {status}");
                return Ok(values);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(2)),
            Err(_) => return Err(failure("phase_child_status", None)),
        }
    }
}

#[cfg(not(unix))]
pub(super) fn bind_blob_command(
    _: &mut Command,
    _: &Path,
    _: &str,
    _: &BTreeSet<&str>,
    _: Deadline,
) -> Result<BTreeMap<String, String>> {
    Err(failure("bounded_child_unsupported", None))
}

fn failure(reason: &'static str, direct_reaped: Option<bool>) -> anyhow::Error {
    ChildFailure {
        operation: OPERATION.into(),
        reason,
        direct_reaped,
    }
    .into()
}

#[cfg(unix)]
struct DeadlinePipe<T> {
    stream: T,
    deadline: Deadline,
}

#[cfg(unix)]
impl<T> DeadlinePipe<T> {
    fn poll<R>(
        &mut self,
        mut operation: impl FnMut(&mut T) -> std::io::Result<R>,
    ) -> std::io::Result<R> {
        use std::io::{Error, ErrorKind};
        loop {
            if self.deadline.reached() {
                return Err(Error::from(ErrorKind::TimedOut));
            }
            match operation(&mut self.stream) {
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_micros(250));
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                result => return result,
            }
        }
    }
}

#[cfg(unix)]
impl<T: std::io::Read> std::io::Read for DeadlinePipe<T> {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        self.poll(|stream| stream.read(bytes))
    }
}

#[cfg(unix)]
impl<T: std::io::Write> std::io::Write for DeadlinePipe<T> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.poll(|stream| stream.write(bytes))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.poll(std::io::Write::flush)
    }
}
