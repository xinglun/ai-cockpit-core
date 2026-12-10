use nix::{
    sys::signal::{SigSet, Signal, raise},
    unistd::getpgrp,
};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

fn wait_for_file(path: &Path) {
    let end = Instant::now() + Duration::from_secs(4);
    while !fs::metadata(path).is_ok_and(|metadata| metadata.len() > 0) {
        assert!(
            Instant::now() < end,
            "fixture marker did not appear: {path:?}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn reap(child: &mut Child) -> ExitStatus {
    let end = Instant::now() + Duration::from_secs(6);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        if Instant::now() >= end {
            let _ = child.kill();
            let _ = child.wait();
            panic!("test fixture exceeded its finite process bound");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn fixture_signals() -> SigSet {
    let mut signals = SigSet::empty();
    for signal in [
        Signal::SIGINT,
        Signal::SIGTERM,
        Signal::SIGHUP,
        Signal::SIGQUIT,
    ] {
        signals.add(signal);
    }
    signals
}

fn main() {
    let mut args = env::args_os().skip(1);
    let mode = args.next().unwrap().into_string().unwrap();
    let root = PathBuf::from(args.next().unwrap());
    assert!(args.next().is_none());
    match mode.as_str() {
        "emit" => {
            io::stdout().write_all(b"bounded child stdout\n").unwrap();
            io::stderr().write_all(b"bounded child stderr\n").unwrap();
            std::process::exit(37);
        }
        "die" => {
            raise(Signal::SIGTERM).unwrap();
            panic!("fixture continued after its unhandled signal");
        }
        _ => {}
    }
    let signals = fixture_signals();
    signals.thread_block().unwrap();
    thread::spawn(|| {
        thread::sleep(Duration::from_secs(6));
        std::process::exit(91);
    });
    match mode.as_str() {
        "peer" => {
            fs::write(root.join("peer-group"), getpgrp().as_raw().to_string()).unwrap();
            fs::write(root.join("peer-ready"), b"ready").unwrap();
            fs::write(
                root.join("peer-signal"),
                (signals.wait().unwrap() as i32).to_string(),
            )
            .unwrap();
        }
        "leader" => {
            let mut peer = Command::new(env::current_exe().unwrap())
                .arg("peer")
                .arg(&root)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            wait_for_file(&root.join("peer-ready"));
            fs::write(root.join("leader-group"), getpgrp().as_raw().to_string()).unwrap();
            fs::write(root.join("leader-ready"), b"ready").unwrap();
            fs::write(
                root.join("leader-signal"),
                (signals.wait().unwrap() as i32).to_string(),
            )
            .unwrap();
            assert!(reap(&mut peer).success());
            thread::sleep(Duration::from_millis(200));
            std::process::exit(41);
        }
        _ => panic!("unexpected fixture mode"),
    }
}
