use std::{
    fs::{File, OpenOptions},
    io::{self, Seek, SeekFrom, Write},
    os::{
        fd::AsFd,
        unix::fs::{FileExt, MetadataExt, OpenOptionsExt},
    },
    path::Path,
    sync::{Arc, Mutex},
    time::Instant,
};
const SLOT_CAP: u64 = 362 * 4096;
const HEADER: usize = 336;
const FRAME_LIMIT: u8 = 48;
pub(crate) const SENTINEL: &str = "AI_COCKPIT_TEMP_WORKSPACE_WORKER_TRACE";
const MAGIC: &[u8] = b"cockpit-linux-worker-observation-v1";

pub(crate) fn prepare(
    path: &Path,
    binding: (u64, u64),
    ordinal: u16,
    group: &str,
    invocation: &str,
) -> io::Result<File> {
    if ordinal >= 362 || !valid_group(group) || !valid_invocation(invocation) {
        return Err(io::Error::other("observation scope unavailable"));
    }
    let mut file = OpenOptions::new()
        .read(true)
        .append(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    if !private_file(&file)? || (meta.dev(), meta.ino()) != binding || meta.len() > SLOT_CAP - 4096
    {
        return Err(io::Error::other("observation slot unavailable"));
    }
    let value = format!(
        "\u{1e}{} {ordinal} {group} {invocation}",
        std::str::from_utf8(MAGIC).unwrap()
    );
    let mut header = [b' '; HEADER];
    header[..value.len()].copy_from_slice(value.as_bytes());
    header[HEADER - 1] = b'\n';
    if file.write(&header)? != HEADER {
        return Err(io::Error::other("observation header incomplete"));
    }
    let offset = file
        .stream_position()?
        .checked_sub(HEADER as u64)
        .ok_or_else(|| io::Error::other("observation header offset unavailable"))?;
    file.seek(SeekFrom::Start(offset))?;
    Ok(file)
}

fn valid_group(s: &str) -> bool {
    s.len() <= 192
        && !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
}

fn valid_invocation(s: &str) -> bool {
    let hex = s.strip_prefix("sha256:").unwrap_or(s);
    hex.len() == 64
        && hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn header_fields(line: &str) -> Option<(u16, &str, &str)> {
    if line.len() != HEADER || !line.ends_with('\n') {
        return None;
    }
    let mut fields = line.trim_end().split(' ');
    let magic = fields.next()?.strip_prefix('\u{1e}')?;
    let ordinal = fields.next()?.parse::<u16>().ok()?;
    let group = fields.next()?;
    let invocation = fields.next()?;
    (magic.as_bytes() == MAGIC
        && ordinal < 362
        && valid_group(group)
        && valid_invocation(invocation)
        && fields.next().is_none())
    .then_some((ordinal, group, invocation))
}

fn private_file(f: &File) -> io::Result<bool> {
    let m = f.metadata()?;
    Ok(m.is_file() && m.nlink() == 1 && m.mode() & 0o777 == 0o600)
}

#[derive(Clone)]
pub(crate) struct Trace(Arc<Mutex<State>>);
struct State {
    file: File,
    ordinal: u16,
    next: u8,
    started: Instant,
    group: String,
}
impl Trace {
    pub(crate) fn from_stdout() -> Option<Self> {
        if std::env::var_os(SENTINEL).as_deref() != Some(std::ffi::OsStr::new("1")) {
            return None;
        }
        let file = File::from(io::stdout().as_fd().try_clone_to_owned().ok()?);
        Self::from_bound(file)
    }
    fn from_bound(mut file: File) -> Option<Self> {
        if !private_file(&file).ok()? || file.metadata().ok()?.len() > SLOT_CAP {
            return None;
        }
        let offset = file.stream_position().ok()?;
        let mut header = [0u8; HEADER];
        file.read_exact_at(&mut header, offset).ok()?;
        let (ordinal, group, _) = header_fields(std::str::from_utf8(&header).ok()?)?;
        Some(Self(Arc::new(Mutex::new(State {
            file,
            ordinal,
            next: 0,
            started: Instant::now(),
            group: group.into(),
        }))))
    }
    pub(crate) fn matches(&self, group: &str) -> bool {
        self.0.lock().is_ok_and(|s| s.group == group)
    }
    pub(crate) fn event(&self, op: u8, out: Option<&'static str>) {
        let Ok(mut s) = self.0.lock() else {
            return;
        };
        if s.next > FRAME_LIMIT {
            return;
        }
        let row = if s.next == FRAME_LIMIT {
            format!("\u{1e}{} overflow\n", s.ordinal)
        } else {
            format!(
                "\u{1e}{} {} {} {} {}\n",
                s.ordinal,
                s.next,
                op,
                s.started.elapsed().as_millis(),
                out.unwrap_or("in")
            )
        };
        s.next += 1;
        // One O_APPEND write. A new RS never repairs a partial previous row.
        if s.file.write(row.as_bytes()).ok() != Some(row.len()) {
            s.next = FRAME_LIMIT + 1;
        }
    }
}

pub(crate) fn span<T, E>(
    t: Option<&Trace>,
    op: u8,
    f: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    if let Some(t) = t {
        t.event(op, None);
    }
    let result = f();
    if let Some(t) = t {
        t.event(op, Some(if result.is_ok() { "ok" } else { "error" }));
    }
    result
}

#[derive(Debug)]
pub(crate) struct Frame {
    pub(crate) op: u8,
    pub(crate) at_ms: u64,
    pub(crate) status: String,
}

pub(crate) fn read_slot(
    path: &Path,
    invocation: &str,
    requested: &[&str],
) -> io::Result<std::collections::BTreeMap<String, (bool, Vec<Frame>)>> {
    use std::io::Read;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let before = file.metadata()?;
    if !private_file(&file)? || before.len() > SLOT_CAP {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = Vec::new();
    (&file).take(SLOT_CAP + 1).read_to_end(&mut bytes)?;
    let after = file.metadata()?;
    if before.len() != bytes.len() as u64
        || before.len() != after.len()
        || before.modified()? != after.modified()?
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bindings = std::collections::BTreeMap::new();
    let mut rows = std::collections::BTreeMap::<String, (bool, Vec<Frame>)>::new();
    for raw in bytes.split_inclusive(|b| *b == b'\n') {
        let Some(index) = raw.iter().rposition(|b| *b == 0x1e) else {
            continue;
        };
        let line = std::str::from_utf8(&raw[index..]).map_err(|_| io::ErrorKind::InvalidData)?;
        if let Some((ordinal, group, scope)) = header_fields(line) {
            if scope != invocation || bindings.insert(ordinal, group).is_some() {
                return Err(io::ErrorKind::InvalidData.into());
            }
            if requested.contains(&group)
                && rows.insert(group.to_owned(), (false, Vec::new())).is_some()
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
            continue;
        }
        let mut fields = line[1..].split_whitespace();
        let Some(ordinal) = fields.next().and_then(|v| v.parse::<u16>().ok()) else {
            continue;
        };
        let Some(row) = bindings
            .get(&ordinal)
            .and_then(|group| rows.get_mut(*group))
        else {
            continue;
        };
        if row.0 {
            continue;
        }
        let frame = (|| {
            if !line.ends_with('\n') {
                return None;
            }
            let seq = fields.next()?.parse::<usize>().ok()?;
            let op = fields.next()?.parse::<u8>().ok()?;
            let at_ms = fields.next()?.parse::<u64>().ok()?;
            let status = fields.next()?;
            let valid = (1..=21).contains(&op);
            (valid
                && seq == row.1.len()
                && seq < FRAME_LIMIT as usize
                && at_ms <= 4_800_000
                && row.1.last().is_none_or(|previous| previous.at_ms <= at_ms)
                && matches!(
                    status,
                    "in" | "ok"
                        | "error"
                        | "returned"
                        | "unknown"
                        | "status"
                        | "eof"
                        | "eof_error"
                        | "cancel"
                        | "unbound"
                        | "reaped"
                        | "retained"
                        | "deadline"
                        | "timed_out"
                        | "rejected"
                        | "spawn_failed"
                        | "wait_failed"
                        | "child_failed"
                )
                && fields.next().is_none())
            .then(|| Frame {
                op,
                at_ms,
                status: status.into(),
            })
        })();
        match frame {
            Some(frame) => row.1.push(frame),
            None => row.0 = true,
        }
    }
    Ok(rows)
}
