use serde_json::{Value, json};
use sha2::Digest;
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
    process::{Child, Command, ExitStatus, Output, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn code(status: ExitStatus) -> i32 {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return -signal;
    }
    status.code().unwrap_or(1)
}

fn drain(
    mut pipe: impl Read + Send + 'static,
    sender: mpsc::Sender<(bool, io::Result<Vec<u8>>)>,
    stdout: bool,
) {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let r = pipe.read_to_end(&mut bytes).map(|_| bytes);
        let _ = sender.send((stdout, r));
    });
}
pub struct Pipes {
    rx: mpsc::Receiver<(bool, io::Result<Vec<u8>>)>,
    stdout: Option<Vec<u8>>,
    stderr: Option<Vec<u8>>,
}
impl Pipes {
    pub fn new(child: &mut Child) -> Self {
        let (tx, rx) = mpsc::channel();
        drain(
            child.stdout.take().expect("configured stdout pipe"),
            tx.clone(),
            true,
        );
        drain(
            child.stderr.take().expect("configured stderr pipe"),
            tx,
            false,
        );
        Self {
            rx,
            stdout: None,
            stderr: None,
        }
    }
    pub fn wait(&mut self, child: &mut Child, limit: Duration) -> io::Result<Output> {
        self.wait_with_status(child, limit, |child| {
            child
                .try_wait()
                .map(|status| status.map(|status| (status, ())))
        })
        .map(|(output, ())| output)
    }

    pub fn wait_with_status<T>(
        &mut self,
        child: &mut Child,
        limit: Duration,
        mut wait_status: impl FnMut(&mut Child) -> io::Result<Option<(ExitStatus, T)>>,
    ) -> io::Result<(Output, T)> {
        let deadline = Instant::now() + limit;
        while self.stdout.is_none() || self.stderr.is_none() {
            let (out, data) = self
                .rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .map_err(|e| match e {
                    mpsc::RecvTimeoutError::Timeout => io::ErrorKind::TimedOut,
                    mpsc::RecvTimeoutError::Disconnected => io::ErrorKind::BrokenPipe,
                })?;
            *if out {
                &mut self.stdout
            } else {
                &mut self.stderr
            } = Some(data?);
        }
        loop {
            if let Some((status, evidence)) = wait_status(child)? {
                return Ok((
                    Output {
                        status,
                        stdout: self.stdout.take().unwrap_or_default(),
                        stderr: self.stderr.take().unwrap_or_default(),
                    },
                    evidence,
                ));
            }
            if Instant::now() >= deadline {
                return Err(io::ErrorKind::TimedOut.into());
            }
            std::thread::sleep(Duration::from_micros(100));
        }
    }
}
pub fn capture(cmd: &mut Command, limit: Duration) -> io::Result<Output> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let result = Pipes::new(&mut child).wait(&mut child, limit);
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}
pub fn exception(e: &io::Error) -> &'static str {
    match e.kind() {
        io::ErrorKind::NotFound => "FileNotFoundError",
        io::ErrorKind::PermissionDenied => "PermissionError",
        io::ErrorKind::TimedOut => "TimeoutExpired",
        _ => "OSError",
    }
}
pub fn text(cmd: &mut Command) -> Option<String> {
    let out = capture(cmd, Duration::from_secs(30)).ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}
pub fn unavailable(reason: impl AsRef<str>) -> Value {
    json!({"available":false,"reason":reason.as_ref()})
}
pub fn atomic_report(path: &Path, value: &Value, creation_mode: u32) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let builder = tempfile::Builder::new();
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::PermissionsExt;
        let mut builder = builder;
        builder.permissions(fs::Permissions::from_mode(creation_mode));
        builder
    };
    #[cfg(not(unix))]
    let _ = creation_mode;
    let mut tmp = builder.tempfile_in(parent)?;
    let serialized = serde_json::to_string_pretty(value)?;
    let mut start = 0;
    for (index, c) in serialized.char_indices().filter(|(_, c)| *c >= '\u{7f}') {
        tmp.write_all(&serialized.as_bytes()[start..index])?;
        for unit in c.encode_utf16(&mut [0; 2]) {
            write!(tmp, "\\u{unit:04x}")?;
        }
        start = index + c.len_utf8();
    }
    tmp.write_all(&serialized.as_bytes()[start..])?;
    tmp.write_all(b"\n")?;
    tmp.flush()?;
    tmp.persist(path)?;
    Ok(())
}
pub fn file_digest(path: &Path) -> Result<String> {
    let mut h = sha2::Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut h)?;
    Ok(format!("{:x}", h.finalize()))
}
pub fn ms(d: Duration) -> f64 {
    d.as_nanos() as f64 / 1_000_000.0
}
pub fn rounded(v: f64) -> f64 {
    (v * 1000.0).round_ties_even() / 1000.0
}
