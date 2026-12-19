use std::{
    collections::BTreeSet,
    io::{self, BufRead, BufReader, Read, Write},
    process::{Command, ExitStatus, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

const MAX_CASES: usize = 4_096;
const MAX_LINE: usize = 2_048;

#[derive(Debug, PartialEq, serde::Serialize)]
pub(super) struct Observation {
    pub(super) completed: usize,
    pub(super) failed: usize,
    pub(super) names: Vec<String>,
}

#[derive(Default)]
struct Scan {
    running: Option<usize>,
    seen: BTreeSet<String>,
    counts: [usize; 3],
    names: Vec<String>,
    footer: Option<bool>,
    in_failure_detail: bool,
    invalid: bool,
}
fn named(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 192
        && value.split("::").all(|segment| {
            !segment.is_empty()
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        })
}
impl Scan {
    fn inspect(&mut self, bytes: &[u8]) {
        let Ok(line) = std::str::from_utf8(bytes) else {
            self.invalid = true;
            return;
        };
        let line = line.trim_end_matches(['\r', '\n']);
        if self.running.is_none() {
            if let Some(count) = line.strip_prefix("running ").and_then(|line| {
                line.strip_suffix(" tests")
                    .or_else(|| line.strip_suffix(" test"))
            }) {
                self.running = count
                    .parse()
                    .ok()
                    .filter(|size| (1..=MAX_CASES).contains(size));
                self.invalid |= self.running.is_none();
            } else {
                self.invalid |= !line.is_empty();
            }
            return;
        }
        if self.footer.is_some() {
            self.invalid |= !line.is_empty();
            return;
        }
        if let Some(summary) = line.strip_prefix("test result: ") {
            let Some((class, fields)) = summary.split_once(". ") else {
                self.invalid = true;
                return;
            };
            let mut fields = fields.split("; ");
            let mut counts = [0; 3];
            for (value, label) in counts.iter_mut().zip([" passed", " failed", " ignored"]) {
                let Some(recorded) = fields
                    .next()
                    .and_then(|part| part.strip_suffix(label))
                    .and_then(|v| v.parse::<usize>().ok())
                else {
                    self.invalid = true;
                    return;
                };
                *value = recorded;
            }
            self.invalid |= counts != self.counts
                || Some(self.seen.len()) != self.running
                || fields.next() != Some("0 measured")
                || fields.next() != Some("0 filtered out")
                || (class != "ok" && class != "FAILED")
                || (class == "ok") != (counts[1] == 0)
                || (counts[1] > 0) != self.in_failure_detail;
            self.footer = Some(class == "ok");
            return;
        }
        if line == "failures:" {
            self.in_failure_detail = true;
        }
        if self.in_failure_detail || line.is_empty() {
            return;
        }
        if let Some(name) = line
            .strip_prefix("test ")
            .and_then(|name| name.strip_suffix(" has been running for over 60 seconds"))
        {
            self.invalid |= !named(name);
            return;
        }
        let Some((name, outcome)) = line
            .strip_prefix("test ")
            .and_then(|line| line.split_once(" ... "))
        else {
            self.invalid = true;
            return;
        };
        let index = match outcome {
            "ok" => 0,
            "FAILED" => 1,
            value if value == "ignored" || value.starts_with("ignored, ") => 2,
            _ => {
                self.invalid = true;
                return;
            }
        };
        if !named(name) || self.seen.len() >= MAX_CASES || !self.seen.insert(name.to_owned()) {
            self.invalid = true;
            return;
        }
        self.counts[index] += 1;
        if index == 1 {
            self.names.push(name.to_owned());
        }
    }
    fn finish(self, code: Option<i32>) -> Option<Observation> {
        if self.invalid
            || self.footer.map(|pass| if pass { 0 } else { 101 }) != code
            || code.is_none()
        {
            return None;
        }
        Some(Observation {
            completed: self.seen.len(),
            failed: self.counts[1],
            names: self.names,
        })
    }
}
fn transparent(input: impl Read, mut output: impl Write) -> io::Result<Scan> {
    let mut scan = Scan::default();
    let mut reader = BufReader::new(input);
    let mut line = Vec::new();
    let mut ignored_oversized_detail = false;
    loop {
        let bytes = reader.fill_buf()?;
        if bytes.is_empty() {
            scan.invalid |= !line.is_empty();
            return Ok(scan);
        }
        let newline = bytes.iter().position(|x| *x == b'\n');
        let chunk = &bytes[..newline.map_or(bytes.len(), |i| i + 1)];
        output.write_all(chunk)?;
        output.flush()?;
        if line.len() + chunk.len() > MAX_LINE && !ignored_oversized_detail {
            if scan.in_failure_detail
                && scan.footer.is_none()
                && !line.starts_with(b"test result: ")
            {
                ignored_oversized_detail = true;
                line.clear();
            } else {
                scan.invalid = true;
            }
        }
        if !scan.invalid && !ignored_oversized_detail {
            line.extend_from_slice(chunk);
            if newline.is_some() {
                scan.inspect(&line);
                line.clear();
            }
        }
        if newline.is_some() {
            ignored_oversized_detail = false;
        }
        let length = chunk.len();
        reader.consume(length);
    }
}

#[derive(serde::Serialize)]
pub(super) struct Scope {
    candidate: String,
    program: String,
    observer: String,
    run: u64,
    attempt: u32,
    ordinal: usize,
}

pub(super) struct Context {
    scope: Scope,
    root: std::path::PathBuf,
}

pub(super) fn context(
    ordinal: usize,
    package: &str,
    target: &str,
    source: &std::path::Path,
    candidate: &str,
    program: &str,
    run: u64,
    attempt: u32,
) -> Option<Context> {
    use sha2::{Digest, Sha256};
    let (role, owned_source) = match (ordinal, package, target) {
        (12, "cockpit-repository", "cockpit_repository") => {
            ("libraries-docs", "crates/cockpit-repository/src/lib.rs")
        }
        (57, "cockpit-cli", "repository_prechecks_regression") => (
            "harness-a",
            "crates/cockpit-cli/tests/repository_prechecks_regression.rs",
        ),
        (3, "cockpit-cli", "ai-cockpit") => ("harness-b", "crates/cockpit-cli/src/main.rs"),
        _ => return None,
    };
    if !source.ends_with(owned_source) {
        return None;
    }
    let root = std::path::PathBuf::from(std::env::var_os("RUNNER_TEMP")?);
    if root.file_name()? != role
        || root.parent()?.file_name()? != "mac-role-work"
        || root.canonicalize().ok()? != root
        || !std::fs::symlink_metadata(&root).ok()?.is_dir()
    {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    if !exe.is_absolute() || exe.canonicalize().ok()? != exe {
        return None;
    }
    let mut handle = std::fs::File::open(&exe).ok()?;
    let meta = handle.metadata().ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > (16 << 20) {
        return None;
    }
    let mut h = Sha256::new();
    let mut buff = [0u8; 8192];
    loop {
        let read = handle.read(&mut buff).ok()?;
        if read == 0 {
            break;
        }
        h.update(&buff[..read]);
    }
    Some(Context {
        root,
        scope: Scope {
            candidate: candidate.into(),
            program: program.into(),
            observer: format!("{:x}", h.finalize()),
            run,
            attempt,
            ordinal,
        },
    })
}

fn persist(root: &std::path::Path, name: &str, record: &impl serde::Serialize) {
    use std::os::unix::fs::OpenOptionsExt;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(root.join(name))
    {
        let _ = serde_json::to_writer(&mut file, record);
    }
}

#[derive(serde::Serialize)]
struct Outcome {
    scope: Scope,
    exit: Option<i32>,
    signal: Option<i32>,
    stdout_eof: bool,
    stderr_eof: bool,
    cases: Option<Observation>,
}

pub(super) fn run_bound(command: &mut Command, context: Context) -> io::Result<ExitStatus> {
    use std::os::unix::process::ExitStatusExt;
    persist(&context.root, "stock-case.in.json", &context.scope);
    let (status, stdout_eof, stderr_eof, cases) = run(command)?;
    persist(
        &context.root,
        "stock-case.out.json",
        &Outcome {
            scope: context.scope,
            exit: status.code(),
            signal: status.signal(),
            stdout_eof,
            stderr_eof,
            cases,
        },
    );
    Ok(status)
}

fn relay_stderr(mut input: impl Read, mut output: impl Write) -> io::Result<()> {
    let mut buf = [0u8; 8192];
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        output.write_all(&buf[..n])?;
        output.flush()?;
    }
}

pub(super) fn run(
    command: &mut Command,
) -> io::Result<(ExitStatus, bool, bool, Option<Observation>)> {
    let mut process = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let out = process.stdout.take().expect("piped observer stdout");
    let err = process.stderr.take().expect("piped observer stderr");
    let (send_o, recv_o) = mpsc::sync_channel(1);
    let (send_e, recv_e) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let _ = send_o.send(transparent(out, io::stdout().lock()));
    });
    thread::spawn(move || {
        let _ = send_e.send(relay_stderr(err, io::stderr().lock()));
    });
    let status = process.wait()?;
    let deadline = std::time::Instant::now() + Duration::from_millis(250);
    let scan = recv_o
        .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
        .ok()
        .and_then(Result::ok);
    let stderr_eof = recv_e
        .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
        .ok()
        .is_some_and(|x| x.is_ok());
    let stdout_eof = scan.is_some();
    Ok((
        status,
        stdout_eof,
        stderr_eof,
        scan.filter(|_| stderr_eof)
            .and_then(|x| x.finish(status.code())),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_ambiguous_duplicate_torn_wrong_exit() {
        let good=b"\nrunning 2 tests\ntest fixture::alpha ... ok\ntest fixture::beta ... FAILED\n\nfailures:\n\ntest result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
        let verify = |input: &[u8], code| {
            let mut out = Vec::new();
            let scan = transparent(input, &mut out).unwrap();
            assert_eq!(out, input);
            scan.finish(code)
        };
        assert_eq!(verify(good, Some(101)).unwrap().names, ["fixture::beta"]);
        assert_eq!(verify(good, Some(0)), None);
        assert_eq!(verify(good, None), None);
        assert_eq!(verify(&good[..good.len() - 1], Some(101)), None);
        assert_eq!(
            verify(
                String::from_utf8_lossy(good)
                    .replace("fixture::beta", "fixture::alpha")
                    .as_bytes(),
                Some(101)
            ),
            None
        );
        assert_eq!(
            verify(
                String::from_utf8_lossy(good)
                    .replace("0 filtered", "1 filtered")
                    .as_bytes(),
                Some(101)
            ),
            None
        );
        assert_eq!(
            verify(&[good.as_slice(), b"foreign stdout\n"].concat(), Some(101)),
            None
        );
    }
}
