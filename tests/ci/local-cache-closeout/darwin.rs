use std::{
    env,
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::Path,
    process::{Command, ExitCode},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[path = "native_child.rs"]
mod native_child;
use native_child::NativeChild;

#[path = "lease_rule.rs"]
mod lease_rule;
use lease_rule::{
    age_candidate, exact_owned_target, observed_wrapper_exit_code, private_owned_lease_metadata,
    private_owned_metadata, retire_lease, return_lease, reuse_lease,
};
const AGE: u64 = 86_400;
const LIMIT: Duration = Duration::from_secs(20);
const O_NOFOLLOW_DARWIN: i32 = 0x0100;
const LOCK_EX_NB: i32 = 2 | 4;
unsafe extern "C" {
    fn flock(fd: i32, operation: i32) -> i32;
    fn geteuid() -> u32;
}

fn fail(message: &str) -> io::Error {
    io::Error::other(message)
}
fn now() -> io::Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs())
}
fn owned(m: &Metadata) -> bool {
    m.uid() == unsafe { geteuid() }
}
fn owned_dir(path: &Path) -> io::Result<Metadata> {
    let m = fs::symlink_metadata(path)?;
    if !private_owned_metadata!(m.is_dir(), m.uid(), unsafe { geteuid() }, m.mode()) {
        return Err(fail("not a private owned directory"));
    }
    Ok(m)
}
fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn init_root(root: &Path) -> io::Result<()> {
    owned_dir(root.parent().ok_or(fail("missing root parent"))?)?;
    let mut b = fs::DirBuilder::new();
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    match b.create(root) {
        Ok(()) => (),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    owned_dir(root)?;
    Ok(())
}
fn lease(root: &Path, id: &str, create: bool) -> io::Result<File> {
    if !valid_id(id) {
        return Err(fail("invalid managed target ID"));
    }
    owned_dir(root)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(create)
        .custom_flags(O_NOFOLLOW_DARWIN | 0x0004)
        .mode(0o600)
        .open(root.join(format!("{id}.lease")))?;
    let m = file.metadata()?;
    if !private_owned_lease_metadata!(
        m.is_file(),
        m.uid(),
        unsafe { geteuid() },
        m.mode(),
        m.nlink()
    ) {
        return Err(fail("not a private owned lease"));
    }
    if unsafe { flock(file.as_raw_fd(), LOCK_EX_NB) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(file)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum State {
    Incomplete,
    Returned,
    Retired(u64),
}
struct Record {
    dev: u64,
    ino: u64,
    state: State,
}
impl Record {
    fn read(file: &mut File) -> io::Result<Self> {
        let mut text = String::new();
        file.take(200).read_to_string(&mut text)?;
        let parts: Vec<_> = text.trim_end_matches('\n').split(' ').collect();
        let parse = |s: &str| s.parse::<u64>().map_err(io::Error::other);
        let [dev, ino, state] = parts.as_slice() else {
            return Err(fail("invalid lease contents"));
        };
        let state = match *state {
            "incomplete" => State::Incomplete,
            "returned" => State::Returned,
            s if s.starts_with("retired:") => State::Retired(parse(&s[8..])?),
            _ => return Err(fail("invalid lease state")),
        };
        Ok(Self {
            dev: parse(dev)?,
            ino: parse(ino)?,
            state,
        })
    }
    fn write(&self, file: &mut File) -> io::Result<()> {
        file.set_len(0)?;
        file.seek(SeekFrom::Start(0))?;
        let state = match self.state {
            State::Incomplete => "incomplete".to_owned(),
            State::Returned => "returned".to_owned(),
            State::Retired(t) => format!("retired:{t}"),
        };
        writeln!(file, "{} {} {}", self.dev, self.ino, state)?;
        file.sync_all()
    }
    fn target(&self, root: &Path, id: &str) -> io::Result<Metadata> {
        let m = owned_dir(&root.join(id))?;
        if !exact_owned_target!(self.dev, self.ino, m.dev(), m.ino(), owned_dir(root)?.dev()) {
            return Err(fail("target identity or filesystem differs from lease"));
        }
        Ok(m)
    }
}

fn reject_checkout(path: &Path) -> io::Result<()> {
    for ancestor in path.ancestors() {
        match fs::symlink_metadata(ancestor.join(".git")) {
            Ok(_) => {
                return Err(fail(
                    "the cache store and wrapper must be outside any Git checkout",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn run(root: &Path, existing: Option<&str>, wrapper: &Path, args: &[String]) -> io::Result<u8> {
    let native = NativeChild::admit(wrapper)?;
    init_root(root)?;
    let mut random = [0u8; 16];
    let id = match existing {
        Some(id) => id.to_owned(),
        None => {
            File::open("/dev/urandom")?.read_exact(&mut random)?;
            random.iter().map(|byte| format!("{byte:02x}")).collect()
        }
    };
    let mut lock = lease(root, &id, existing.is_none())?;
    let dir = root.join(&id);
    let mut record = if existing.is_some() {
        let mut r = Record::read(&mut lock)?;
        r.target(root, &id)?;
        r.state = reuse_lease!(r.state).ok_or(fail("target is retired or indeterminate"))?;
        r
    } else {
        let mut b = fs::DirBuilder::new();
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        b.create(&dir)?;
        let m = owned_dir(&dir)?;
        Record {
            dev: m.dev(),
            ino: m.ino(),
            state: State::Incomplete,
        }
    };
    record.write(&mut lock)?;
    println!("managed target: {id}");
    let result = Command::new(native.recheck()?)
        .arg(&dir)
        .args(args)
        .env("CARGO_TARGET_DIR", &dir)
        .status()?;
    native.recheck()?;
    let code = observed_wrapper_exit_code!(result.code());
    let (returned, code) = return_lease!(record.state, code)
        .ok_or(fail("wrapper exit was indeterminate; target remains held"))?;
    record.state = returned;
    record.write(&mut lock)?;
    Ok(code)
}

fn retire(root: &Path, id: &str, confirmation: &str) -> io::Result<()> {
    let mut lock = lease(root, id, false)?;
    let mut r = Record::read(&mut lock)?;
    r.target(root, id)?;
    r.state = retire_lease!(
        r.state,
        confirmation,
        now()?,
        |left: &str, right: &str| left == right
    )
    .ok_or(fail("no newly returned wrapper run"))?;
    r.write(&mut lock)
}

fn scan(target: &Path, dev: u64, latest: i64) -> io::Result<()> {
    let mut pending = vec![target.to_owned()];
    while let Some(at) = pending.pop() {
        let m = fs::symlink_metadata(&at)?;
        if m.dev() != dev || !owned(&m) || m.mtime() > latest || (!m.is_file() && !m.is_dir()) {
            return Err(fail(
                "recent, foreign, link, special file, or mounted entry",
            ));
        }
        if m.is_dir() {
            for entry in fs::read_dir(at)? {
                pending.push(entry?.path());
            }
        }
    }
    Ok(())
}
fn clean(root: &Path, id: &str, apply: bool) -> io::Result<()> {
    let mut lock = lease(root, id, false)?;
    let record = Record::read(&mut lock)?;
    record.target(root, id)?;
    let cutoff = now()?.checked_sub(AGE).ok_or(fail("invalid clock"))?;
    if !age_candidate!(record.state, cutoff) {
        return Err(match record.state {
            State::Retired(_) => fail("retention period has not elapsed"),
            _ => fail("no explicit retirement"),
        });
    }
    let target = root.join(id);
    scan(&target, record.dev, cutoff as i64)?;
    record.target(root, id)?;
    if apply {
        fs::remove_dir_all(&target)?;
    }
    println!("{} {id}", if apply { "removed" } else { "would remove" });
    Ok(())
}
fn summary(root: &Path) -> io::Result<()> {
    if !root.exists() {
        println!("no managed targets");
        return Ok(());
    }
    owned_dir(root)?;
    let (mut ready, mut held) = (0usize, 0usize);
    for entry in fs::read_dir(root)? {
        let e = entry?;
        let name = e.file_name();
        let Some(id) = name.to_str().filter(|name| valid_id(name)) else {
            continue;
        };
        match clean(root, id, false) {
            Ok(()) => ready += 1,
            Err(e) => {
                held += 1;
                println!("hold {id}: {e}");
            }
        }
    }
    println!("ready={ready} held={held}");
    Ok(())
}
fn bounded(exe: &Path, args: &[String]) -> io::Result<u8> {
    let mut child = Command::new(exe).arg("_worker").args(args).spawn()?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status
                .code()
                .and_then(|n| u8::try_from(n).ok())
                .unwrap_or(1));
        }
        if start.elapsed() >= LIMIT {
            child.kill()?;
            let _ = child.try_wait();
            return Err(fail("operation timed out; no completed cleanup claimed"));
        }
        thread::sleep(Duration::from_millis(25));
    }
}
pub fn handle() -> io::Result<u8> {
    let exe = env::current_exe()?.canonicalize()?;
    let root = exe
        .parent()
        .ok_or(fail("missing executable parent"))?
        .join("managed-disposable-targets");
    let parent = root.parent().ok_or(fail("storage parent is unavailable"))?;
    owned_dir(parent)?;
    reject_checkout(parent)?;
    let args: Vec<_> = env::args().skip(1).collect();
    let validate_wrapper_args = |tail: &[String]| -> io::Result<()> {
        for index in [0, 3] {
            let path = Path::new(&tail[index]).canonicalize()?;
            if !path.is_dir() || path.starts_with(&root) {
                return Err(fail(
                    "checkout, logs and receipts must remain outside managed targets",
                ));
            }
        }
        Ok(())
    };
    match args.as_slice() {
        [mode, sep, wrapper, tail @ ..] if mode == "run" && sep == "--" && tail.len() == 4 => {
            validate_wrapper_args(tail)?;
            run(&root, None, Path::new(wrapper), tail)
        }
        [mode, id, sep, wrapper, tail @ ..]
            if mode == "reuse" && sep == "--" && tail.len() == 4 =>
        {
            validate_wrapper_args(tail)?;
            run(&root, Some(id), Path::new(wrapper), tail)
        }
        [mode, id, confirmation] if mode == "retire" => {
            retire(&root, id, confirmation)?;
            Ok(0)
        }
        [mode] if mode == "summary" => bounded(&exe, &args),
        [mode, _] if mode == "check" || mode == "apply" => bounded(&exe, &args),
        [worker, mode] if worker == "_worker" && mode == "summary" => {
            summary(&root)?;
            Ok(0)
        }
        [worker, mode, id] if worker == "_worker" && (mode == "check" || mode == "apply") => {
            clean(&root, id, mode == "apply")?;
            Ok(0)
        }
        _ => Err(fail(
            "use run -- NATIVE_EXECUTABLE SOURCE SHA BASE DEST, reuse ID -- NATIVE_EXECUTABLE SOURCE SHA BASE DEST, retire ID --cleanup-confirmed, summary, check ID or apply ID",
        )),
    }
}
pub fn main() -> ExitCode {
    match handle() {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("cache held or cleanup incomplete: {e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
#[path = "darwin_tests.rs"]
mod tests;
