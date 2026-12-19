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
const MAX_REPORT: usize = 16;

#[derive(Debug, PartialEq)]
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
        if index == 1 && self.names.len() < MAX_REPORT {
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
        if line.len() + chunk.len() > MAX_LINE {
            scan.invalid = true;
        }
        if !scan.invalid {
            line.extend_from_slice(chunk);
            if newline.is_some() {
                scan.inspect(&line);
                line.clear();
            }
        }
        let length = chunk.len();
        reader.consume(length);
    }
}

pub(super) fn run(command: &mut Command) -> io::Result<(ExitStatus, bool, Option<Observation>)> {
    let mut process = command.stdout(Stdio::piped()).spawn()?;
    let stdout = process.stdout.take().expect("piped observer stdout");
    let (send, receive) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let result = transparent(stdout, io::stdout().lock());
        let _ = send.send(result);
    });
    let status = process.wait()?;
    let scan = receive
        .recv_timeout(Duration::from_millis(250))
        .ok()
        .and_then(Result::ok);
    let eof = scan.is_some();
    Ok((
        status,
        eof,
        scan.and_then(|scan| scan.finish(status.code())),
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
