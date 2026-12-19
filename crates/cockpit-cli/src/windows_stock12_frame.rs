use std::collections::BTreeSet;

pub(super) const FRAME_CAP: usize = 524_288;
const ROW_CAP: usize = 4096;
const CASE_CAP: usize = 16;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Proven<'a> {
    pub passed: usize,
    pub failed: usize,
    pub ignored: usize,
    pub names: Vec<&'a str>,
}

fn decimal(field: &str) -> Option<usize> {
    (!field.is_empty() && field.len() <= 6 && field.bytes().all(|b| b.is_ascii_digit()))
        .then(|| field.parse().ok())
        .flatten()
}

fn count(item: &str, label: &str) -> Option<usize> {
    decimal(item.strip_suffix(label)?)
}

pub(super) fn case_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 192
        && name.split("::").all(|part| {
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
}

pub(super) fn verify(
    bytes: &[u8],
    exit: i32,
    mut edge: impl FnMut(u8, bool, bool),
) -> Option<Proven<'_>> {
    edge(61, true, true);
    let valid_size = !bytes.is_empty() && bytes.len() <= FRAME_CAP;
    edge(61, false, valid_size);
    if !valid_size {
        return None;
    }
    edge(62, true, true);
    let text = std::str::from_utf8(bytes)
        .ok()
        .filter(|text| text.ends_with('\n'));
    edge(62, false, text.is_some());
    let mut lines = text?.lines().skip_while(|line| line.is_empty());
    edge(63, true, true);
    let declared = (|| {
        let (n, unit) = lines.next()?.strip_prefix("running ")?.split_once(' ')?;
        let n = decimal(n)?;
        (n <= ROW_CAP && n != 0 && unit == if n == 1 { "test" } else { "tests" }).then_some(n)
    })();
    edge(63, false, declared.is_some());
    let declared = declared?;
    edge(64, true, true);
    let roster = (|| {
        let (mut passed, mut ignored) = (0, 0);
        let mut all = BTreeSet::new();
        let mut failed = BTreeSet::new();
        let mut names = Vec::new();
        for _ in 0..declared {
            let (name, outcome) = lines.next()?.strip_prefix("test ")?.split_once(" ... ")?;
            if !case_name(name) || !all.insert(name) {
                return None;
            }
            match outcome {
                "ok" => passed += 1,
                "ignored" => ignored += 1,
                other
                    if other
                        .strip_prefix("ignored, ")
                        .is_some_and(|reason| !reason.is_empty()) =>
                {
                    ignored += 1;
                }
                "FAILED" => {
                    failed.insert(name);
                    if names.len() < CASE_CAP {
                        names.push(name);
                    }
                }
                _ => return None,
            }
        }
        Some((passed, ignored, failed, names))
    })();
    edge(64, false, roster.is_some());
    let (passed, ignored, failed, names) = roster?;
    edge(65, true, true);
    let footer = (|| {
        if !failed.is_empty() {
            if !lines.next()?.is_empty() || lines.next()? != "failures:" {
                return None;
            }
            let mut last_rollup = None;
            for row in &mut lines {
                if row == "failures:" {
                    last_rollup = Some(BTreeSet::new());
                } else if let Some(rollup) = &mut last_rollup {
                    if let Some(footer) = row.strip_prefix("test result: ") {
                        if *rollup != failed {
                            return None;
                        }
                        return Some(footer);
                    }
                    if !row.is_empty() {
                        let name = row.strip_prefix("    ")?;
                        if !failed.contains(name) || !rollup.insert(name) {
                            return None;
                        }
                    }
                }
            }
            return None;
        }
        lines
            .find(|line| !line.is_empty())?
            .strip_prefix("test result: ")
    })();
    edge(65, false, footer.is_some());
    let footer = footer?;
    edge(66, true, true);
    let matched = (|| {
        let expected = if failed.is_empty() {
            "ok. "
        } else {
            "FAILED. "
        };
        let mut fields = footer.strip_prefix(expected)?.split("; ");
        let pass = count(fields.next()?, " passed")?;
        let bad = count(fields.next()?, " failed")?;
        let skip = count(fields.next()?, " ignored")?;
        let measured = count(fields.next()?, " measured")?;
        let _filtered = count(fields.next()?, " filtered out")?;
        let duration = fields
            .next()?
            .strip_prefix("finished in ")?
            .strip_suffix('s')?;
        let (whole, fraction) = duration.split_once('.')?;
        decimal(whole)?;
        decimal(fraction)?;
        (fields.next().is_none()
            && lines.all(str::is_empty)
            && (pass, bad, skip, measured) == (passed, failed.len(), ignored, 0)
            && exit == if failed.is_empty() { 0 } else { 101 })
        .then_some(Proven {
            passed,
            failed: failed.len(),
            ignored,
            names,
        })
    })();
    edge(66, false, matched.is_some());
    matched
}

use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
    sync::Mutex,
    time::Instant,
};

fn regular_read(path: &Path, cap: usize) -> Option<Vec<u8>> {
    let mut open = OpenOptions::new();
    open.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        open.custom_flags(0x0020_0000);
    }
    let file = open.open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > cap as u64 {
        return None;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return None;
        }
    }
    let mut out = Vec::new();
    file.take(cap as u64 + 1).read_to_end(&mut out).ok()?;
    (out.len() <= cap && out.len() as u64 == meta.len()).then_some(out)
}

fn owner(root: &Path, check: u8) -> Option<String> {
    let row = String::from_utf8(regular_read(
        &root.join(format!("windows-native-v1-check-{check}.enter")),
        256,
    )?)
    .ok()?;
    let fields = row.strip_suffix('\n')?.split(' ').collect::<Vec<_>>();
    let ["v1", head, tree, id, ms, "enter", "none"] = fields.as_slice() else {
        return None;
    };
    let hex = |s: &str| {
        s.len() == 40
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    };
    (matches!(check, 11 | 12)
        && *id == format!("check-{check}")
        && hex(head)
        && hex(tree)
        && ms.parse::<u64>().is_ok())
    .then_some(row)
}

pub(super) struct Capture {
    out: Mutex<File>,
    frame: Mutex<(Vec<u8>, bool)>,
    start: Instant,
}

impl Capture {
    pub fn open(inner_diagnostics: &Path, check: u8) -> Option<Self> {
        if inner_diagnostics.file_name()?.to_str()? != "diagnostics" {
            return None;
        }
        let inner = inner_diagnostics.parent()?;
        let root = inner.parent()?;
        if !inner.file_name()?.to_str()?.starts_with('w')
            || fs::canonicalize(root).ok()? != root
            || fs::canonicalize(inner).ok()? != inner
        {
            return None;
        }
        let stamp = owner(root, check)?;
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(root.join(format!("windows-stock-check-{check}-observation-v1")))
            .ok()?;
        out.write_all(stamp.as_bytes()).ok()?;
        Some(Self {
            out: Mutex::new(out),
            frame: Mutex::new((Vec::new(), false)),
            start: Instant::now(),
        })
    }

    pub fn phase(&self, step: u8, enter: bool, ok: bool, rc: Option<i32>) {
        let edge = if enter { "in" } else { "out" };
        let state = if enter {
            "entered"
        } else if ok {
            "returned"
        } else {
            "error"
        };
        let rc = rc.map_or_else(|| "-".to_owned(), |n| n.to_string());
        self.write(format!(
            "{step} {edge} {state} {} {rc}\n",
            self.start.elapsed().as_millis()
        ));
    }

    fn write(&self, row: String) {
        if let Ok(mut out) = self.out.lock() {
            let _ = out.write_all(row.as_bytes());
        }
    }

    pub fn finish_fixtures(&self, hints: impl Iterator<Item = impl std::fmt::Display>, exit: i32) {
        let mut packet = String::new();
        let mut count = 0;
        for hint in hints.take(56) {
            use std::fmt::Write;
            if writeln!(packet, "windows_stock_fixture_summary_v1 11 {hint} {exit}").is_err()
                || packet.len() > 4096
            {
                return;
            }
            count += 1;
        }
        if count > 55 {
            return;
        }
        packet.push_str(&format!("fixtures {exit} {count}\n"));
        self.write(packet);
    }

    pub fn line(&self, row: &[u8]) {
        if let Ok(mut frame) = self.frame.lock() {
            if frame.1 {
                return;
            }
            if row.len() > FRAME_CAP.saturating_sub(frame.0.len()) {
                frame.0.clear();
                frame.1 = true;
            } else {
                frame.0.extend_from_slice(row);
            }
        }
    }

    pub fn finish(&self, exit: i32) {
        if let Ok(frame) = self.frame.lock() {
            if frame.1 {
                self.phase(61, true, true, None);
                self.phase(61, false, false, None);
            } else if let Some(proof) = verify(&frame.0, exit, |s, enter, ok| {
                self.phase(s, enter, ok, None)
            }) {
                self.write(format!(
                    "proof {exit} {} {} {} {} {}\n",
                    proof.passed,
                    proof.failed,
                    proof.ignored,
                    proof.failed - proof.names.len(),
                    if proof.names.is_empty() {
                        "-".to_owned()
                    } else {
                        proof.names.join(",")
                    }
                ));
            }
        }
    }
}
