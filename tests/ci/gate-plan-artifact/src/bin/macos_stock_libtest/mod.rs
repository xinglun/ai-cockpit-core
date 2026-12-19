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
    pub(super) projection: &'static str,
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
            projection: "strict_rows",
        })
    }
}
fn transparent(input: impl Read, mut output: impl Write) -> io::Result<(Scan, recovery::Stream)> {
    let mut scan = Scan::default();
    let mut recovery = recovery::Stream::default();
    let mut reader = BufReader::new(input);
    let mut line = Vec::new();
    let mut ignored_oversized_detail = false;
    loop {
        let bytes = reader.fill_buf()?;
        if bytes.is_empty() {
            scan.invalid |= !line.is_empty();
            return Ok((scan, recovery));
        }
        let newline = bytes.iter().position(|x| *x == b'\n');
        let chunk = &bytes[..newline.map_or(bytes.len(), |i| i + 1)];
        output.write_all(chunk)?;
        output.flush()?;
        recovery.feed(chunk);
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
    withheld_reason: Option<&'static str>,
}

pub(super) fn run_bound(command: &mut Command, context: Context) -> io::Result<ExitStatus> {
    use std::os::unix::process::ExitStatusExt;
    persist(&context.root, "stock-case.in.json", &context.scope);
    let (status, stdout_eof, stderr_eof, cases, withheld_reason) = run(command)?;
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
            withheld_reason,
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
) -> io::Result<(
    ExitStatus,
    bool,
    bool,
    Option<Observation>,
    Option<&'static str>,
)> {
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
    let (cases, reason) = match (scan, status.code(), stderr_eof) {
        (Some((primary, fallback)), Some(code @ (0 | 101)), true) => {
            if let Some(first) = primary.finish(Some(code)) {
                (Some(first), None)
            } else {
                match fallback.finish(code, true, true) {
                    Ok(final_roster) => (
                        Some(Observation {
                            completed: final_roster.completed,
                            failed: final_roster.failed.len(),
                            names: final_roster.failed,
                            projection: "pretty_footer",
                        }),
                        None,
                    ),
                    Err(why) => (None, Some(why)),
                }
            }
        }
        (_, _, false) | (None, _, _) => (None, Some("missing_direct_eof")),
        _ => (None, Some("non_libtest_exit")),
    };
    Ok((status, stdout_eof, stderr_eof, cases, reason))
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
            scan.0.finish(code)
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

mod recovery {
    use std::collections::BTreeSet;
    const CAP: usize = 4096;
    const LINE: usize = 2048;
    #[derive(Debug, PartialEq)]
    pub struct Report {
        pub completed: usize,
        pub failed: Vec<String>,
    }
    pub type Result = std::result::Result<Report, &'static str>;
    #[derive(Default)]
    struct Scan {
        population: Option<usize>,
        started: BTreeSet<String>,
        names: Vec<String>,
        headers: usize,
        malformed_list: bool,
        footer: Option<(bool, usize, usize, usize)>,
        invalid: bool,
    }
    fn named(s: &str) -> bool {
        !s.is_empty()
            && s.len() <= 192
            && s.split("::")
                .all(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
    }
    impl Scan {
        fn line(&mut self, line: &[u8]) {
            let Ok(line) = std::str::from_utf8(line) else {
                self.invalid |= self.footer.is_some() || line.starts_with(b"test result: ");
                self.malformed_list |= self.headers != 0;
                return;
            };
            let line = line.trim_end_matches(['\r', '\n']);
            if line.is_empty() {
                return;
            }
            if self.footer.is_some() {
                self.invalid = true;
                return;
            }
            if let Some(value) = line
                .strip_prefix("running ")
                .and_then(|x| x.strip_suffix(" tests").or_else(|| x.strip_suffix(" test")))
            {
                if self.population.is_some() || self.headers != 0 {
                    self.invalid = true;
                    return;
                }
                self.population = value.parse().ok().filter(|n| (1..=CAP).contains(n));
                self.invalid |= self.population.is_none();
                return;
            }
            if self.population.is_none() {
                return;
            }
            if line == "failures:" {
                self.headers += 1;
                self.invalid |= self.headers > 2;
                self.names.clear();
                self.malformed_list = false;
                return;
            }
            if let Some(value) = line.strip_prefix("test result: ") {
                self.footer = footer(value);
                self.invalid |= self.footer.is_none();
                return;
            }
            if self.headers != 0 {
                if let Some(name) = line.strip_prefix("    ").filter(|x| named(x)) {
                    if self.names.len() >= CAP {
                        self.invalid = true;
                    } else {
                        self.names.push(name.to_owned());
                    }
                } else {
                    self.malformed_list = true;
                }
                return;
            }
            if let Some((name, _)) = line
                .strip_prefix("test ")
                .and_then(|x| x.split_once(" ... "))
                && named(name)
            {
                self.invalid |= self.started.len() >= CAP || !self.started.insert(name.to_owned());
            }
        }
        fn long(&mut self, prefix: &[u8]) {
            if self.footer.is_some() || prefix.starts_with(b"test result: ") {
                self.invalid = true;
            }
            if self.headers != 0 {
                self.malformed_list = true;
            }
            if self.headers == 0 {
                self.line(prefix);
            }
        }
        fn finish(self, exit: i32, stdout_eof: bool, stderr_eof: bool) -> Result {
            if !stdout_eof || !stderr_eof || !matches!(exit, 0 | 101) {
                return Err("missing_direct_eof");
            }
            if self.invalid {
                return Err("ambiguous_pretty");
            }
            let total = self.population.ok_or("missing_population")?;
            let (ok, passed, failed, ignored) = self.footer.ok_or("missing_summary")?;
            if self.started.len() != total
                || passed
                    .checked_add(failed)
                    .and_then(|x| x.checked_add(ignored))
                    != Some(total)
                || ok != (exit == 0)
                || ok != (failed == 0)
            {
                return Err("unbound_population");
            }
            if failed == 0 {
                if self.headers != 0 {
                    return Err("unexpected_failure_header");
                }
            } else if self.headers != 2
                || self.malformed_list
                || self.names.len() != failed
                || !self.names.windows(2).all(|pair| pair[0] < pair[1])
                || !self.names.iter().all(|n| self.started.contains(n))
            {
                return Err("unbound_failure_roster");
            }
            Ok(Report {
                completed: total,
                failed: self.names,
            })
        }
    }
    fn footer(s: &str) -> Option<(bool, usize, usize, usize)> {
        let (class, parts) = s.split_once(". ")?;
        let ok = match class {
            "ok" => true,
            "FAILED" => false,
            _ => return None,
        };
        let mut fields = parts.split("; ");
        fn number<'a>(fields: &mut impl Iterator<Item = &'a str>, suffix: &str) -> Option<usize> {
            fields.next()?.strip_suffix(suffix)?.parse().ok()
        }
        let passed = number(&mut fields, " passed")?;
        let failed = number(&mut fields, " failed")?;
        let ignored = number(&mut fields, " ignored")?;
        if fields.next() != Some("0 measured") || fields.next() != Some("0 filtered out") {
            return None;
        }
        if let Some(duration) = fields.next() {
            let t = duration.strip_prefix("finished in ")?.strip_suffix('s')?;
            if t.is_empty()
                || t.len() > 22
                || !t.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                || fields.next().is_some()
            {
                return None;
            }
        }
        Some((ok, passed, failed, ignored))
    }

    #[derive(Default)]
    pub(super) struct Stream {
        parser: Scan,
        line: Vec<u8>,
        skipped: bool,
    }
    impl Stream {
        pub(super) fn feed(&mut self, chunk: &[u8]) {
            if !self.skipped {
                let n = chunk.len().min(LINE.saturating_sub(self.line.len()));
                self.line.extend_from_slice(&chunk[..n]);
                if n != chunk.len() {
                    self.parser.long(&self.line);
                    self.line.clear();
                    self.skipped = true;
                }
            }
            if chunk.last() == Some(&b'\n') {
                if !self.skipped {
                    self.parser.line(&self.line);
                    self.line.clear();
                }
                self.skipped = false;
            }
        }
        pub(super) fn finish(self, exit: i32, stdout_eof: bool, stderr_eof: bool) -> Result {
            if !self.line.is_empty() || self.skipped {
                return Err("partial_line");
            }
            self.parser.finish(exit, stdout_eof, stderr_eof)
        }
    }
}
