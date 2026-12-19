#[cfg(target_os = "macos")]
#[path = "macos_stock_libtest/mod.rs"]
mod stock_libtest;

#[cfg(target_os = "macos")]
mod macos {
    use serde::{Deserialize, Serialize};
    use sha2::{Digest, Sha256};
    use std::{
        env,
        ffi::OsString,
        fs::{self, File},
        io::{self, Read, Write},
        os::unix::{net::UnixStream, process::ExitStatusExt},
        path::{Path, PathBuf},
        process::{Command, ExitStatus},
        time::Duration,
    };

    const PLAN_ENV: &str = "COCKPIT_MAC_CHILD_PLAN";
    const SOCKET_ENV: &str = "COCKPIT_MAC_CHILD_SOCKET";
    const PLAN_LIMIT: u64 = 1024 * 1024;
    const RECEIPT_LIMIT: usize = 8192;

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Plan {
        parent: u32,
        run: u64,
        attempt: u32,
        candidate: String,
        entries: Vec<Entry>,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Entry {
        identity: Identity,
        program: PathBuf,
        sha256: String,
        mode: Mode,
    }

    #[derive(Deserialize, Serialize)]
    #[serde(deny_unknown_fields)]
    struct Identity {
        package: String,
        target: String,
        source: PathBuf,
    }

    #[derive(Deserialize)]
    #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
    enum Mode {
        Native {
            arguments: Vec<OsString>,
        },
        Rustdoc {
            crate_name: String,
            directory: PathBuf,
        },
    }

    #[derive(Serialize)]
    struct Receipt<'a> {
        parent: u32,
        run: u64,
        attempt: u32,
        candidate: &'a str,
        identity: &'a Identity,
        program_sha256: &'a str,
        kind: &'static str,
        code: Option<i32>,
        signal: Option<i32>,
    }

    fn error(message: &'static str) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, message)
    }

    fn read_plan(path: &Path) -> io::Result<Plan> {
        if !fs::symlink_metadata(path)?.is_file() {
            return Err(error("observation plan must be regular"));
        }
        let mut bytes = Vec::new();
        File::open(path)?
            .take(PLAN_LIMIT + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > PLAN_LIMIT {
            return Err(error("observation plan too large"));
        }
        serde_json::from_slice(&bytes).map_err(io::Error::other)
    }

    fn exact_option<'a>(arguments: &'a [OsString], option: &str) -> Option<&'a std::ffi::OsStr> {
        let mut matches = arguments
            .iter()
            .enumerate()
            .filter(|(_, argument)| *argument == option);
        let (index, _) = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        arguments.get(index + 1).map(OsString::as_os_str)
    }

    fn is_hex_digest(value: &str) -> bool {
        value.len() == 64
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
    }

    fn decision(
        plan: &Plan,
        parent: u32,
        invocation: &str,
        arguments: &[OsString],
    ) -> io::Result<usize> {
        if plan.parent != parent
            || plan.run == 0
            || plan.attempt == 0
            || !is_hex_digest(&plan.candidate)
            || plan.entries.is_empty()
            || plan.entries.len() > 4096
        {
            return Err(error("unbound observation plan"));
        }
        let mut matched =
            plan.entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| match (&entry.mode, invocation) {
                    (Mode::Native { arguments: exact }, "native") => {
                        arguments.split_first().is_some_and(|(program, rest)| {
                            Path::new(program) == entry.program && rest == exact
                        })
                    }
                    (
                        Mode::Rustdoc {
                            crate_name,
                            directory,
                        },
                        "rustdoc",
                    ) => {
                        !arguments.iter().any(|value| {
                            value.to_str().is_some_and(|text| {
                                text == "--test-args" || text.starts_with("--test-args=")
                            })
                        }) && exact_option(arguments, "--crate-name")
                            .is_some_and(|value| value == crate_name.as_str())
                            && exact_option(arguments, "--test-run-directory")
                                .is_some_and(|value| Path::new(value) == directory)
                            && exact_option(arguments, "--test").is_some_and(|value| {
                                fs::canonicalize(value)
                                    .is_ok_and(|path| path == entry.identity.source)
                            })
                    }
                    _ => false,
                });
        let (index, entry) = matched
            .next()
            .ok_or_else(|| error("unexpected Cargo child"))?;
        if matched.next().is_some()
            || !is_hex_digest(&entry.sha256)
            || entry.identity.package.is_empty()
            || entry.identity.target.is_empty()
            || !entry.identity.source.is_absolute()
            || !entry.program.is_absolute()
            || fs::canonicalize(&entry.program)? != entry.program
        {
            return Err(error("ambiguous or invalid Cargo child"));
        }
        let mut file = File::open(&entry.program)?;
        let mut digest = Sha256::new();
        io::copy(&mut file, &mut digest)?;
        if format!("{:x}", digest.finalize()) != entry.sha256 {
            return Err(error("Cargo child fingerprint changed"));
        }
        Ok(index)
    }

    fn return_code(status: ExitStatus) -> i32 {
        status
            .code()
            .unwrap_or_else(|| status.signal().map_or(1, |signal| 128 + signal))
    }

    fn run() -> io::Result<i32> {
        let mut arguments = env::args_os();
        let invocation = arguments
            .next()
            .ok_or_else(|| error("missing invocation"))?;
        let rustdoc = Path::new(&invocation)
            .file_name()
            .is_some_and(|file| file == "cockpit-macos-rustdoc-observer");
        let kind = if rustdoc {
            "rustdoc"
        } else if arguments.next().is_some_and(|arg| arg == "native") {
            "native"
        } else {
            return Err(error("expected explicit native mode"));
        };
        let args = arguments.collect::<Vec<_>>();
        let plan_path = env::var_os(PLAN_ENV).ok_or_else(|| error("missing observation plan"))?;
        let socket =
            env::var_os(SOCKET_ENV).ok_or_else(|| error("missing observation connection"))?;
        let plan = read_plan(Path::new(&plan_path))?;
        let parent = rustix::process::getppid()
            .ok_or_else(|| error("Cargo parent unavailable"))?
            .as_raw_nonzero()
            .get() as u32;
        let ordinal = decision(&plan, parent, kind, &args)?;
        let entry = &plan.entries[ordinal];
        let workload_args = if rustdoc { &args[..] } else { &args[1..] };
        let mut command = Command::new(&entry.program);
        command
            .args(workload_args)
            .env_remove(PLAN_ENV)
            .env_remove(SOCKET_ENV)
            .env_remove("RUSTDOC");
        for key in env::vars_os().map(|(key, _)| key) {
            if key.to_str().is_some_and(|value| {
                value.starts_with("CARGO_TARGET_") && value.ends_with("_RUNNER")
            }) {
                command.env_remove(key);
            }
        }
        let status = if kind == "native"
            && ordinal == 11
            && workload_args.is_empty()
            && entry.identity.package == "cockpit-repository"
            && entry.identity.target == "cockpit_repository"
            && entry.identity.source.ends_with("crates/cockpit-repository/src/lib.rs")
        {
            let (status, eof, observed) = super::stock_libtest::run(&mut command)?;
            let target = if cfg!(target_arch = "aarch64") { "aarch64-apple-darwin" } else { "x86_64-apple-darwin" };
            let code = status.code().unwrap_or(-1);
            let signal = status.signal().unwrap_or(0);
            let binding = format!(
                "scope_sha256={} target={target} run={} attempt={} ordinal=12 program_sha256={} exit={code} signal={signal} eof={eof}",
                plan.candidate, plan.run, plan.attempt, entry.sha256,
            );
            if let Some(record) = observed {
                eprintln!("mac_stock_library_case {binding} observed={} failures={} omitted={} names={}",
                    record.completed, record.failed, record.failed.saturating_sub(record.names.len()), record.names.join(","));
            } else {
                eprintln!("mac_stock_library_case {binding} state=unavailable");
            }
            status
        } else {
            command.status()?
        };
        let mut connection = UnixStream::connect(socket)?;
        connection.set_write_timeout(Some(Duration::from_secs(2)))?;
        let receipt = Receipt {
            parent,
            run: plan.run,
            attempt: plan.attempt,
            candidate: &plan.candidate,
            identity: &entry.identity,
            program_sha256: &entry.sha256,
            kind,
            code: status.code(),
            signal: status.signal(),
        };
        let mut bytes = serde_json::to_vec(&receipt).map_err(io::Error::other)?;
        if bytes.len() >= RECEIPT_LIMIT {
            return Err(error("Cargo observation too large"));
        }
        bytes.push(b'\n');
        connection.write_all(&bytes)?;
        Ok(return_code(status))
    }

    pub(super) fn main() {
        match run() {
            Ok(code) => std::process::exit(code),
            Err(error) => {
                eprintln!("Mac Cargo child observation rejected: {error}");
                std::process::exit(1);
            }
        }
    }
}
#[cfg(target_os = "macos")]
fn main() {
    macos::main();
}
#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("Mac observation requires native macOS");
    std::process::exit(2);
}
