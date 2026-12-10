#![cfg(unix)]

use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use std::{
    env, fs,
    os::unix::{fs::PermissionsExt, process::ExitStatusExt},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};

static SEQUENCE: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let label = format!(
            "cockpit deadline {} {}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        );
        let dir = env::temp_dir().join(label);
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn command(&self, launcher: &Launcher, seconds: &str, mode: &str) -> Command {
        let mut command = launcher.command(seconds);
        command
            .arg(env!("CARGO_BIN_EXE_cockpit-close-deadline-test-child"))
            .arg(mode)
            .arg(&self.0);
        command
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Launcher {
    program: PathBuf,
    ours: bool,
}

impl Launcher {
    fn command(&self, seconds: &str) -> Command {
        let mut command = Command::new(&self.program);
        if self.ours {
            command.args([seconds, "--"]);
        } else {
            command.arg(seconds);
        }
        command
    }
}

fn launchers() -> Vec<Launcher> {
    let mut result = vec![Launcher {
        program: env!("CARGO_BIN_EXE_cockpit-ci-release-close-deadline").into(),
        ours: true,
    }];
    if let Some(gnu) = env::var_os("COCKPIT_GNU_TIMEOUT_ORACLE") {
        result.push(Launcher {
            program: gnu.into(),
            ours: false,
        });
    }
    result
}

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

#[test]
fn preserves_normal_exit_and_forwards_original_child_output() {
    for launcher in launchers() {
        let fixture = Fixture::new();
        let status = launcher
            .command("1")
            .arg("/usr/bin/false")
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(1));
        let output = fixture.command(&launcher, "1", "emit").output().unwrap();
        assert_eq!(output.status.code(), Some(37), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("bounded child stdout"));
        assert!(String::from_utf8_lossy(&output.stderr).contains("bounded child stderr"));
    }
}

#[test]
fn retains_a_signaled_child_exit_and_distinguishes_missing_from_nonexecutable() {
    for launcher in launchers() {
        let fixture = Fixture::new();
        let status = fixture
            .command(&launcher, "1", "die")
            .output()
            .unwrap()
            .status;
        assert_eq!(status.signal(), Some(Signal::SIGTERM as i32), "{status:?}");

        let absent = launcher
            .command("1")
            .arg(fixture.0.join("absent"))
            .output()
            .unwrap();
        assert_eq!(absent.status.code(), Some(127), "{absent:?}");
        assert!(!absent.stderr.is_empty(), "{absent:?}");

        let nonexecutable = fixture.0.join("not executable");
        fs::write(&nonexecutable, b"data only").unwrap();
        fs::set_permissions(&nonexecutable, fs::Permissions::from_mode(0o644)).unwrap();
        let denied = launcher.command("1").arg(nonexecutable).output().unwrap();
        assert_eq!(denied.status.code(), Some(126), "{denied:?}");
    }
}

#[test]
fn timeout_sends_term_to_the_real_group_reaps_and_returns_124() {
    for launcher in launchers() {
        let fixture = Fixture::new();
        let start = Instant::now();
        let mut child = fixture
            .command(&launcher, "2", "leader")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        assert_eq!(reap(&mut child).code(), Some(124));
        assert_eq!(
            fixture.read("leader-signal"),
            (Signal::SIGTERM as i32).to_string()
        );
        assert_eq!(
            fixture.read("peer-signal"),
            (Signal::SIGTERM as i32).to_string()
        );
        assert_eq!(fixture.read("leader-group"), fixture.read("peer-group"));
        assert!(start.elapsed() >= Duration::from_millis(2100));
    }
}

#[test]
fn cancellation_forwards_the_actual_signal_to_both_group_members() {
    for launcher in launchers() {
        for signal in [Signal::SIGINT, Signal::SIGTERM] {
            let fixture = Fixture::new();
            let mut child = fixture
                .command(&launcher, "5", "leader")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            wait_for_file(&fixture.0.join("leader-ready"));
            kill(Pid::from_raw(child.id() as i32), signal).unwrap();
            assert_eq!(reap(&mut child).code(), Some(41));
            assert_eq!(fixture.read("leader-signal"), (signal as i32).to_string());
            assert_eq!(fixture.read("peer-signal"), (signal as i32).to_string());
            assert_eq!(fixture.read("leader-group"), fixture.read("peer-group"));
        }
    }
}
