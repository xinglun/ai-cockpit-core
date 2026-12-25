use std::{env, fs, io::Write, process, thread, time::Duration};

fn main() {
    #[cfg(unix)]
    if let Some(code) = development_fixture() { process::exit(code); }
    let args = env::args().skip(1).collect::<Vec<_>>();
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    let code = match args.as_slice() {
        ["exit", code] => *code,
        ["marker", path, code] => {
            fs::write(path, b"unexpected").expect("write dependent gate marker");
            code
        }
        ["streams", stdout, stderr, code] => {
            println!("{stdout}");
            eprintln!("{stderr}");
            code
        }
        ["structured-state-diagnostic"] => {
            println!(
                r#"{{"diagnostic":{{"actual":"bad","expected":"ok","field":"state","file":"docs/index.md"}},"state":"failed"}}"#
            );
            println!("{:>40000}", "outside-the-diagnostic-limit");
            "7"
        }
        #[cfg(target_os = "linux")]
        ["linux-timeout-owner"] => linux_timeout_owner(),
        #[cfg(target_os = "linux")]
        ["linux-timeout-child"] => {
            thread::sleep(Duration::from_secs(2));
            fs::write("target/timeout-child-too-late", b"").expect("record worker completion");
            "0"
        }
        ["late-warning"] => {
            let mut stdout = std::io::stdout().lock();
            stdout
                .write_all(&[b'x'; 65_540])
                .expect("write full profile payload");
            stdout
                .write_all(b"\nwarning: late marker\n")
                .expect("write final warning");
            "0"
        }
        ["output", message, code] => {
            println!("{message}");
            code
        }
        ["append", log, message] => {
            append_line(log, message);
            "0"
        }
        ["append-and-check", log, message, ready] => {
            append_line(log, message);
            if fs::metadata(ready).is_ok_and(|metadata| metadata.is_file()) {
                "0"
            } else {
                "1"
            }
        }
        ["write", path, message] => {
            fs::write(path, message).expect("write gate marker");
            "0"
        }
        ["touch", path] => {
            let path = std::path::Path::new(path);
            fs::create_dir_all(path.parent().expect("marker parent"))
                .expect("create marker directory");
            fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(path)
                .expect("create fixture marker");
            "0"
        }
        ["subsecond-worker"] => {
            print!("started");
            std::io::stdout().flush().expect("send initial gate output");
            run_worker(&["wait-subsecond"]);
        }
        ["wait-subsecond"] => {
            thread::sleep(Duration::from_millis(800));
            fs::write("target/gate-too-late", b"late").expect("record worker completion");
            "0"
        }
        [
            mode @ ("supervised-worker" | "supervised-worker-empty-marker"),
            millis,
        ] => {
            let marker = if *mode == "supervised-worker" {
                "started"
            } else {
                ""
            };
            run_worker(&["wait-worker", marker, millis]);
        }
        ["wait-worker", marker, millis] => {
            fs::write("target/gate-started", marker).expect("record worker start");
            thread::sleep(Duration::from_millis(
                millis.parse().expect("worker wait in milliseconds"),
            ));
            fs::write("target/gate-too-late", b"late").expect("record worker completion");
            "0"
        }
        ["failure", code, marker @ ("alpha" | "beta")] => {
            if *marker == "alpha" {
                println!(r#"{{"diagnostic":{{"field":"state"}},"state":"failed"}}"#);
            }
            println!("lifecycle_transition_stale {marker}");
            if *marker == "alpha" {
                println!("{:>40000}", "end-of-alpha");
            }
            code
        }
        _ => panic!("unexpected gate fixture arguments: {args:?}"),
    };
    process::exit(code.parse().expect("exact fixture exit code"));
}

fn append_line(path: &str, message: &str) {
    writeln!(
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .expect("open attempt log"),
        "{message}"
    )
    .expect("record attempt");
}

fn run_worker(args: &[&str]) -> ! {
    let status = process::Command::new(env::current_exe().expect("worker executable"))
        .args(args)
        .status()
        .expect("execute worker in the gate process group");
    process::exit(status.code().unwrap_or(1));
}

#[cfg(target_os = "linux")]
fn linux_timeout_owner() -> ! {
    let mut child = process::Command::new(env::current_exe().expect("child executable"))
        .arg("linux-timeout-child")
        .spawn()
        .expect("start live timeout child");
    let child_pid = child.id();
    let owner_stat = fs::read_to_string("/proc/self/stat").expect("read own actual proc identity");
    let child_stat = fs::read_to_string(format!("/proc/{child_pid}/stat"))
        .expect("read actual child's proc identity");
    fs::write(
        "target/timeout-process-identities",
        format!("{child_pid}\n{owner_stat}{child_stat}"),
    )
    .expect("record live process identities");
    let status = child.wait().expect("wait for live timeout child");
    process::exit(status.code().unwrap_or(1));
}

#[cfg(unix)]
fn development_fixture() -> Option<i32> {
    use std::{io::Read, os::unix::ffi::OsStrExt, process::Command};
    let mode = env::var("COCKPIT_DEV_TEST_MODE").ok()?;
    let mut arguments = env::args_os().skip(1);
    let first = arguments.next()?;
    match (mode.as_str(), first.to_str()) {
        ("exact-input", _) => {
            let mut output = std::io::stdout().lock();
            output.write_all(first.as_bytes()).unwrap();
            let mut input = Vec::new();
            std::io::stdin().read_to_end(&mut input).unwrap();
            output.write_all(&input).unwrap();
            Some(0)
        }
        ("stalled-planning", Some("gate-plan")) => {
            fs::write("target/development/planner-started", b"started").unwrap();
            thread::sleep(Duration::from_secs(60));
            Some(0)
        }
        ("unconfirmed-driver", Some("local-gates")) => {
            unsafe extern "C" { fn signal(signal: i32, handler: usize) -> usize; }
            const SIGTERM: i32 = 15;
            const IGNORE: usize = 1;
            assert_ne!(unsafe { signal(SIGTERM, IGNORE) }, usize::MAX);
            fs::write("target/development-pending/driver-started", b"started").unwrap();
            thread::sleep(Duration::from_secs(8));
            fs::write("target/development-pending/driver-settled", b"settled").unwrap();
            Some(0)
        }
        ("unconfirmed-driver", _) => Some(Command::new(env::var_os("COCKPIT_DEV_TEST_RUNTIME").unwrap())
            .arg(first)
            .args(arguments)
            .env_remove("COCKPIT_DEV_TEST_MODE")
            .status().unwrap().code().unwrap_or(1)),
        _ => None,
    }
}
