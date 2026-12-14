use super::{git, repo};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const STATE: &str = "refs/ai-cockpit/fixture/runtime-state";
const ALIAS: &str = "refs/ai-cockpit/fixture/direct-state-ancestor";
const PREPARED: &[u8] = b"start: ok\nprepare: ok\n";
const PREPARED_CRLF: &[u8] = b"start: ok\r\nprepare: ok\r\n";

fn pinned_git() -> PathBuf {
    let git = if cfg!(windows) { "git.exe" } else { "git" };
    std::env::split_paths(&std::env::var_os("PATH").expect("native test PATH"))
        .map(|dir| dir.join(git))
        .filter(|candidate| candidate.is_absolute() && candidate.is_file())
        .find_map(|candidate| candidate.canonicalize().ok())
        .expect("test requires a native Git executable")
}

fn command(binary: &Path, root: &Path) -> Command {
    assert!(binary.is_absolute());
    let mut command = Command::new(binary);
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(key);
        }
    }
    command
        .arg("-C")
        .arg(root)
        .args(["-c", "core.logAllRefUpdates=false"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_ALLOW_PROTOCOL", "");
    command
}

struct Transaction(Child);

impl Drop for Transaction {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn prepared(binary: &Path, root: &Path, parent: &str, next: &str) -> Transaction {
    let child = command(binary, root)
        .args(["update-ref", "--no-deref", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("start pinned Git transaction");
    let mut tx = Transaction(child);
    let input = tx.0.stdin.as_mut().unwrap();
    writeln!(input, "start\nupdate {STATE} {next} {parent}\nprepare").unwrap();
    input.flush().unwrap();
    let mut output = tx.0.stdout.take().unwrap();
    let (send, result) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut prepared = Vec::new();
        let mut bounded = BufReader::new((&mut output).take(PREPARED_CRLF.len() as u64));
        let read = bounded
            .read_until(b'\n', &mut prepared)
            .and_then(|_| bounded.read_until(b'\n', &mut prepared));
        let _ = send.send(read.map(|_| (prepared, output)));
    });
    let (response, output) = result
        .recv_timeout(Duration::from_secs(5))
        .expect("bounded prepare response")
        .expect("Git completed prepare");
    assert!(matches!(response.as_slice(), PREPARED | PREPARED_CRLF));
    tx.0.stdout = Some(output);
    tx
}

#[test]
fn locked_direct_type_is_checked_before_the_supervisor_commits_one_state_ref() {
    let binary = pinned_git();
    let (fixture, parent, next) = repo();
    let root = fixture.path();
    git(root, &["update-ref", ALIAS, &parent]);
    let on_disk_alias = std::fs::read_to_string(root.join(ALIAS))
        .expect("the files backend stores the fixture's direct ref as a loose file");
    assert_eq!(on_disk_alias.trim(), parent);
    for symbolic in [true, false] {
        if symbolic {
            git(root, &["symbolic-ref", STATE, ALIAS]);
        } else {
            git(root, &["update-ref", "--no-deref", STATE, &parent]);
        }
        let mut tx = prepared(&binary, root, &parent, &next);
        assert!(root.join(format!("{STATE}.lock")).is_file());
        let type_observation = command(&binary, root)
            .args(["symbolic-ref", "--quiet", "--no-recurse", STATE])
            .output()
            .unwrap();
        assert!(type_observation.stderr.is_empty());
        let finish = if symbolic {
            assert!(type_observation.status.success());
            assert_eq!(
                String::from_utf8(type_observation.stdout).unwrap().trim(),
                ALIAS
            );
            b"abort\n".as_slice()
        } else {
            assert_eq!(type_observation.status.code(), Some(1));
            assert!(type_observation.stdout.is_empty());
            b"commit\n".as_slice()
        };
        tx.0.stdin.take().unwrap().write_all(finish).unwrap();
        assert!(tx.0.wait().unwrap().success());
        if symbolic {
            assert_eq!(git(root, &["symbolic-ref", STATE]), ALIAS);
            assert_eq!(git(root, &["rev-parse", STATE]), parent);
        } else {
            assert_eq!(git(root, &["rev-parse", STATE]), next);
        }
        assert_eq!(git(root, &["rev-parse", ALIAS]), parent);
        assert!(!root.join(format!("{STATE}.lock")).exists());
    }
}
