use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Instant,
};

const LIMIT: u64 = 256;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResultKind {
    Enter,
    Passed,
    ChildNonzero(i32),
    Deadline,
    Io,
    Rejected,
    EvidenceMissing,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Observation {
    pub elapsed_ms: u64,
    pub kind: ResultKind,
}

#[derive(Clone)]
pub struct WindowsTrace {
    root: PathBuf,
    head: String,
    tree: String,
    started: Instant,
}

fn valid_hash(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|x| x.is_ascii_digit() || (b'a'..=b'f').contains(&x))
}

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 72
        && value
            .bytes()
            .all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || matches!(x, b'-' | b'_'))
}

impl WindowsTrace {
    pub fn new(root: &Path, head: &str, tree: &str) -> io::Result<Self> {
        if !valid_hash(head) || !valid_hash(tree) || root.canonicalize()? != root {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self {
            root: root.into(),
            head: head.into(),
            tree: tree.into(),
            started: Instant::now(),
        })
    }

    fn path(&self, id: &str, enter: bool) -> io::Result<PathBuf> {
        if !valid_id(id) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(self.root.join(format!(
            "windows-native-v1-{id}.{}",
            if enter { "enter" } else { "leave" }
        )))
    }

    pub fn observe(&self, id: &str, kind: ResultKind) -> io::Result<()> {
        let elapsed = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let (label, code) = match kind {
            ResultKind::Enter => ("enter", None),
            ResultKind::Passed => ("passed", None),
            ResultKind::ChildNonzero(code) if code != 0 => ("child_nonzero", Some(code)),
            ResultKind::ChildNonzero(_) => return Err(io::ErrorKind::InvalidData.into()),
            ResultKind::Deadline => ("deadline", None),
            ResultKind::Io => ("io", None),
            ResultKind::Rejected => ("rejected", None),
            ResultKind::EvidenceMissing => ("evidence_missing", None),
        };
        let code = code.map_or_else(|| "none".into(), |n| n.to_string());
        let enter = kind == ResultKind::Enter;
        let path = self.path(id, enter)?;
        let mut output = OpenOptions::new().write(true).create_new(true).open(path)?;
        writeln!(
            output,
            "v1 {} {} {id} {elapsed} {label} {code}",
            self.head, self.tree
        )?;
        drop(output);
        if self.read(id, enter)?
            != Some(Observation {
                elapsed_ms: elapsed,
                kind,
            })
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(())
    }

    pub fn read(&self, id: &str, enter: bool) -> io::Result<Option<Observation>> {
        let path = self.path(id, enter)?;
        if self.root.canonicalize()? != self.root {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(0x0020_0000);
        }
        let file: File = match options.open(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            other => other?,
        };
        let meta = file.metadata()?;
        if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        let mut data = String::new();
        file.take(LIMIT + 1).read_to_string(&mut data)?;
        if data.len() as u64 > LIMIT || !data.is_ascii() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let record = data.strip_suffix('\n').ok_or(io::ErrorKind::InvalidData)?;
        let fields = record.split(' ').collect::<Vec<_>>();
        let ["v1", head, tree, key, ms, state, code] = fields.as_slice() else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        if *head != self.head || *tree != self.tree || *key != id {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let elapsed_ms = ms.parse::<u64>().map_err(|_| io::ErrorKind::InvalidData)?;
        if elapsed_ms.to_string() != *ms
            || elapsed_ms > u64::from(super::MAX_WINDOWS_NATIVE_SUITE_MINUTES + 1) * 60_000
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let kind = match (*state, *code) {
            ("enter", "none") => ResultKind::Enter,
            ("passed", "none") => ResultKind::Passed,
            ("deadline", "none") => ResultKind::Deadline,
            ("io", "none") => ResultKind::Io,
            ("rejected", "none") => ResultKind::Rejected,
            ("evidence_missing", "none") => ResultKind::EvidenceMissing,
            ("child_nonzero", code) => {
                let n = code
                    .parse::<i32>()
                    .map_err(|_| io::ErrorKind::InvalidData)?;
                if n == 0 || n.to_string() != code {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                ResultKind::ChildNonzero(n)
            }
            _ => return Err(io::ErrorKind::InvalidData.into()),
        };
        if enter != (kind == ResultKind::Enter) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Some(Observation { kind, elapsed_ms }))
    }
}
