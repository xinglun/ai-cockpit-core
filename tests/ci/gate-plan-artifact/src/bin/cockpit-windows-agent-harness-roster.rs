#[cfg(any(test, all(target_os = "windows", target_arch = "x86_64")))]
mod roster {
    use std::collections::BTreeSet;

    fn valid_name(name: &str) -> bool {
        !name.is_empty()
            && name.len() <= 256
            && name.split("::").all(|part| {
                let mut bytes = part.bytes();
                bytes
                    .next()
                    .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                    && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
            })
    }

    pub(super) fn parse_list(input: &str) -> Option<BTreeSet<&str>> {
        let mut names = BTreeSet::new();
        for line in input.lines().filter(|line| !line.is_empty()) {
            let name = line.strip_suffix(": test")?;
            if !valid_name(name) || !names.insert(name) || names.len() > 4096 {
                return None;
            }
        }
        (!names.is_empty()).then_some(names)
    }

    pub(super) fn parse_result<'a>(
        input: &'a str,
        roster: &BTreeSet<&str>,
        code: i32,
    ) -> Option<Vec<&'a str>> {
        let lines: Vec<_> = input.lines().collect();
        let (start, _) = lines.iter().enumerate().find(|(_, l)| !l.is_empty())?;
        let count = roster.len();
        let noun = if count == 1 { "test" } else { "tests" };
        if *lines.get(start)? != format!("running {count} {noun}") {
            return None;
        }
        let mut seen = BTreeSet::new();
        let mut passed = 0;
        let mut ignored = 0;
        let mut failed = BTreeSet::new();
        for line in lines.get(start + 1..start + 1 + count)? {
            let (name, state) = line.strip_prefix("test ")?.split_once(" ... ")?;
            if !roster.contains(name) || !seen.insert(name) {
                return None;
            }
            match state {
                "ok" => passed += 1,
                "FAILED" => {
                    failed.insert(name);
                }
                state if state == "ignored" || state.starts_with("ignored, ") => ignored += 1,
                _ => return None,
            }
        }
        let (state, expected_code) = if failed.is_empty() {
            ("ok", 0)
        } else {
            ("FAILED", 101)
        };
        let terminal = format!(
            "test result: {state}. {passed} passed; {} failed; {ignored} ignored; 0 measured; 0 filtered out; finished in ",
            failed.len()
        );
        let (end, line) = lines
            .iter()
            .enumerate()
            .rev()
            .find(|(_, l)| !l.is_empty())?;
        let duration = line.strip_prefix(&terminal)?.strip_suffix('s')?;
        if code != expected_code
            || end < start + 1 + count
            || duration.is_empty()
            || !duration.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            || lines
                .iter()
                .filter(|l| l.starts_with("test result: "))
                .count()
                != 1
        {
            return None;
        }
        if !failed.is_empty() {
            let final_section = lines.get(end.checked_sub(failed.len() + 2)?..end)?;
            let mut section = BTreeSet::new();
            if final_section.first() != Some(&"failures:")
                || final_section.last() != Some(&"")
                || final_section[1..final_section.len() - 1].iter().any(|row| {
                    row.strip_prefix("    ")
                        .is_none_or(|name| !section.insert(name))
                })
                || section != failed
            {
                return None;
            }
        }
        Some(failed.into_iter().collect())
    }

    pub(super) fn owned_artifact_layout(
        target: &std::path::Path,
        artifact: &std::path::Path,
        name: &str,
        extension: Option<&str>,
    ) -> bool {
        let Some(file) = artifact.file_name().and_then(|n| n.to_str()) else {
            return false;
        };
        let Some(stem) = (if let Some(ext) = extension {
            file.strip_suffix(&format!(".{ext}"))
        } else {
            Some(file)
        }) else {
            return false;
        };
        let Some(hash) = stem.strip_prefix(name).and_then(|n| n.strip_prefix('-')) else {
            return false;
        };
        hash.len() == 16
            && hash
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && artifact.parent().is_some_and(|parent| {
                parent == target.join("debug/deps")
                    || parent
                        == target
                            .join("debug/build/cockpit-agent")
                            .join(hash)
                            .join("out")
            })
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        const LIST: &str = "git::linked: test\nother: test\n";
        const RED: &str = "\nrunning 2 tests\ntest other ... ok\ntest git::linked ... FAILED\n\nfailures:\n\n---- git::linked stdout ----\nprivate ignored panic text\n\n\nfailures:\n    git::linked\n\ntest result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
        const GREEN: &str = "\nrunning 2 tests\ntest other ... ignored, reason\ntest git::linked ... ok\n\ntest result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.01s\n\n";

        #[test]
        fn allows_only_reviewed_cargo_layouts_and_matching_artifact_hash() {
            use std::path::Path;
            let target = Path::new("owned-target");
            let name = "cockpit_agent";
            let file = "cockpit_agent-0123456789abcdef.exe";
            for dir in [
                "debug/deps",
                "debug/build/cockpit-agent/0123456789abcdef/out",
            ] {
                assert!(owned_artifact_layout(
                    target,
                    &target.join(dir).join(file),
                    name,
                    Some("exe")
                ));
            }
            for dir in [
                "debug/build/cockpit-agent/f123456789abcdef/out",
                "debug/build/another/0123456789abcdef/out",
                "debug/build/cockpit-agent/0123456789abcdef",
                "release/deps",
                "../foreign/debug/deps",
            ] {
                assert!(!owned_artifact_layout(
                    target,
                    &target.join(dir).join(file),
                    name,
                    Some("exe")
                ));
            }
            assert!(!owned_artifact_layout(
                target,
                &target.join("debug/deps").join(file),
                "different_target",
                Some("exe")
            ));
            assert!(!owned_artifact_layout(
                target,
                &target.join("debug/deps").join(file),
                name,
                None
            ));
            assert!(!owned_artifact_layout(
                target,
                &target.join("debug/deps/cockpit_agent-0123456789ABCDEF.exe"),
                name,
                Some("exe")
            ));
        }

        #[test]
        fn binds_native_name_with_roster_exit_and_summary() {
            let roster = parse_list(LIST).expect("exact native roster");
            assert_eq!(parse_result(RED, &roster, 101), Some(vec!["git::linked"]));
            assert_eq!(parse_result(GREEN, &roster, 0), Some(vec![]));
        }

        #[test]
        fn fails_closed_on_ambiguous_or_invented_scope() {
            let roster = parse_list(LIST).unwrap();
            for value in [
                RED.replace("git::linked", "not_in_roster"),
                RED.replace("1 failed", "0 failed"),
                RED.replace("    git::linked", "    other"),
                RED.replace("running 2 tests", "running 1 test"),
                format!(
                    "{RED}test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n"
                ),
            ] {
                assert!(parse_result(&value, &roster, 101).is_none());
            }
            assert!(parse_result(RED, &roster, 0).is_none());
            assert!(parse_list("x: test\nx: test\n").is_none());
            assert!(parse_list("x: benchmark\n").is_none());
            assert!(parse_list("x: test\noutside: \n").is_none());
        }
    }
}
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
use roster::{owned_artifact_layout, parse_list, parse_result};
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
#[path = "../../../../../crates/cockpit-verification/src/execution/windows_owned_process.rs"]
pub mod windows_owned_process;

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod native {
    use super::{
        owned_artifact_layout, parse_list, parse_result,
        windows_owned_process::output_windows_command_until,
    };
    use anyhow::{Context, Result, ensure};
    use serde_json::Value;
    use sha2::{Digest, Sha256};
    use std::{
        collections::{BTreeMap, BTreeSet},
        env, fs,
        io::{self, Read, Seek, SeekFrom},
        num::NonZeroUsize,
        os::windows::fs::MetadataExt,
        path::{Path, PathBuf},
        process::{Command, Output},
        time::{Duration, Instant},
    };

    const TARGETS: [&str; 10] = [
        "cockpit_agent",
        "cleanup_resume",
        "context",
        "detection",
        "doctor",
        "gitlab_observation",
        "install",
        "isolation",
        "outcome_delivery",
        "outcome_host_command",
    ];
    const C: &str = "d9ba2d052878b703d9e98b01b5a163eeeea799b8";
    const TREE: &str = "4a297adc7de11565daf1601dde1f3912d14d2a64";

    fn observe(command: &mut Command, cutoff: Instant, bytes: usize) -> Result<Output> {
        let deadline = cutoff.min(Instant::now() + Duration::from_secs(900));
        Ok(output_windows_command_until(
            command,
            deadline,
            NonZeroUsize::new(bytes).unwrap(),
        )?)
    }

    fn regular(path: &Path) -> Result<()> {
        ensure!(path.is_absolute(), "not an absolute artifact");
        let stat = fs::symlink_metadata(path)?;
        ensure!(
            stat.is_file() && stat.file_attributes() & 0x400 == 0,
            "not a regular artifact"
        );
        for parent in path.ancestors().skip(1) {
            let stat = fs::symlink_metadata(parent)?;
            ensure!(
                stat.is_dir() && stat.file_attributes() & 0x400 == 0,
                "linked artifact parent"
            );
        }
        Ok(())
    }

    fn sha(path: &Path) -> Result<String> {
        regular(path)?;
        let mut file = fs::File::open(path)?;
        ensure!(
            file.metadata()?.len() <= 512 * 1024 * 1024,
            "oversized input"
        );
        let mut hash = Sha256::new();
        io::copy(&mut file, &mut hash)?;
        Ok(format!("{:x}", hash.finalize()))
    }

    fn pin(path: &Path, wanted: &str) -> Result<()> {
        ensure!(sha(path)? == wanted, "pinned input changed");
        Ok(())
    }

    fn pe(path: &Path) -> Result<()> {
        regular(path)?;
        let mut file = fs::File::open(path)?;
        let mut dos = [0; 64];
        file.read_exact(&mut dos)?;
        ensure!(&dos[..2] == b"MZ", "not DOS PE prefix");
        let offset = u32::from_le_bytes(dos[60..64].try_into()?);
        ensure!((64..=1024 * 1024).contains(&offset), "invalid PE offset");
        file.seek(SeekFrom::Start(offset.into()))?;
        let mut header = [0; 26];
        file.read_exact(&mut header)?;
        ensure!(
            &header[..6] == b"PE\0\0\x64\x86"
                && u16::from_le_bytes(header[22..24].try_into()?) & 0x2002 == 0x0002
                && header[24..26] == [0x0b, 0x02],
            "not a Windows x64 PE executable"
        );
        Ok(())
    }

    fn binding(git: &Path, repo: &Path, cutoff: Instant) -> Result<()> {
        for (args, expected) in [
            (&["rev-parse", "--verify", "HEAD"][..], C),
            (&["rev-parse", "--verify", "HEAD^{tree}"][..], TREE),
            (
                &[
                    "status",
                    "--porcelain=v1",
                    "--untracked-files=all",
                    "--ignored=matching",
                ][..],
                "",
            ),
        ] {
            let result = observe(Command::new(git).current_dir(repo).args(args), cutoff, 8192)?;
            ensure!(
                result.status.success()
                    && result.stderr.is_empty()
                    && std::str::from_utf8(&result.stdout)?.trim_end() == expected,
                "candidate changed"
            );
        }
        Ok(())
    }

    fn artifact_roster(
        input: &[u8],
        repo: &Path,
        target_dir: &Path,
    ) -> Result<BTreeMap<String, (PathBuf, String)>> {
        let package_manifest = repo
            .join("crates/cockpit-agent/Cargo.toml")
            .canonicalize()?;
        let target_dir = target_dir.canonicalize()?;
        let mut records = BTreeMap::new();
        let mut physical = BTreeSet::new();
        let mut finished = false;
        for line in std::str::from_utf8(input)?.lines() {
            ensure!(!finished, "record after terminal");
            let row: Value = serde_json::from_str(line)?;
            match row["reason"].as_str() {
                Some("build-finished") => {
                    ensure!(
                        row["success"].as_bool() == Some(true),
                        "Cargo build did not finish successfully"
                    );
                    finished = true;
                }
                Some("compiler-message") => {
                    ensure!(
                        row["message"]["level"].as_str() != Some("warning"),
                        "Cargo compile warning"
                    );
                }
                Some("compiler-artifact") => {
                    let Some(executable) = row["executable"].as_str() else {
                        continue;
                    };
                    if row["target"]["kind"] == serde_json::json!(["custom-build"]) {
                        continue;
                    }
                    ensure!(
                        row["profile"]["test"].as_bool() == Some(true),
                        "unexpected Cargo executable"
                    );
                    let manifest = Path::new(
                        row["manifest_path"]
                            .as_str()
                            .context("manifest path unavailable")?,
                    );
                    ensure!(
                        manifest.canonicalize()? == package_manifest,
                        "wrong Cargo package"
                    );
                    let target = &row["target"];
                    let name = target["name"].as_str().context("target name unavailable")?;
                    ensure!(TARGETS.contains(&name), "unexpected harness");
                    let (kind, source) = if name == "cockpit_agent" {
                        ("lib", repo.join("crates/cockpit-agent/src/lib.rs"))
                    } else {
                        (
                            "test",
                            repo.join(format!("crates/cockpit-agent/tests/{name}.rs")),
                        )
                    };
                    ensure!(
                        target["kind"] == serde_json::json!([kind]),
                        "wrong harness kind"
                    );
                    let src = Path::new(target["src_path"].as_str().context("source unavailable")?);
                    ensure!(
                        src.canonicalize()? == source.canonicalize()?,
                        "wrong harness source"
                    );
                    let path = PathBuf::from(executable);
                    let actual = path.canonicalize()?;
                    ensure!(
                        owned_artifact_layout(&target_dir, &actual, name, Some("exe"))
                            && physical.insert(actual),
                        "unowned or duplicate executable"
                    );
                    pe(&path)?;
                    let digest = sha(&path)?;
                    ensure!(
                        records.insert(name.to_owned(), (path, digest)).is_none(),
                        "duplicate target"
                    );
                }
                Some("build-script-executed") => {}
                _ => anyhow::bail!("unknown Cargo record"),
            }
        }
        ensure!(
            finished && records.len() == TARGETS.len(),
            "incomplete Cargo artifact roster"
        );
        Ok(records)
    }

    fn set_child_env(cmd: &mut Command, tmp: &Path, target: &Path, path: &std::ffi::OsStr) {
        cmd.env_clear()
            .env("PATH", path)
            .env("CARGO_TARGET_DIR", target)
            .env("TMPDIR", tmp)
            .env("TMP", tmp)
            .env("TEMP", tmp)
            .env("CARGO_NET_OFFLINE", "true")
            .env("RUSTFLAGS", "-D warnings")
            .env(
                "CARGO_BUILD_JOBS",
                std::thread::available_parallelism()
                    .map_or(1, NonZeroUsize::get)
                    .to_string(),
            );
        for key in [
            "HOME",
            "USERPROFILE",
            "CARGO_HOME",
            "RUSTC",
            "RUSTDOC",
            "SystemRoot",
            "SystemDrive",
            "WINDIR",
            "INCLUDE",
            "LIB",
            "LIBPATH",
        ] {
            if let Some(value) = env::var_os(key) {
                cmd.env(key, value);
            }
        }
    }

    #[derive(Clone, Copy)]
    pub(super) enum Phase {
        Prep,
        Compile,
        Artifact,
        List,
        Test,
        Terminal,
    }

    impl Phase {
        pub(super) fn label(self) -> &'static str {
            match self {
                Self::Prep => "prep",
                Self::Compile => "compile",
                Self::Artifact => "artifact",
                Self::List => "list",
                Self::Test => "test",
                Self::Terminal => "terminal",
            }
        }
    }

    pub(super) struct Failure {
        phase: Phase,
        reason: &'static str,
        code: Option<i32>,
    }

    impl Failure {
        pub(super) fn line(&self) -> String {
            let code = self
                .code
                .map_or("none".to_owned(), |value| value.to_string());
            format!(
                "windows_agent_roster_terminal v=2 candidate={C} tree={TREE} phase={} reason={} child_exit={code} cleanup=not_attested formal=false",
                self.phase.label(),
                self.reason
            )
        }
    }

    fn failure(phase: Phase, reason: &'static str, code: Option<i32>) -> Failure {
        Failure {
            phase,
            reason,
            code,
        }
    }

    fn capture_failure(phase: Phase, error: anyhow::Error) -> Failure {
        let reason = match error.downcast_ref::<io::Error>().map(io::Error::kind) {
            Some(io::ErrorKind::TimedOut) => "deadline",
            Some(io::ErrorKind::InvalidData) => "capture_invalid",
            _ => "capture_io",
        };
        failure(phase, reason, None)
    }

    struct Prepared {
        repo: PathBuf,
        tmp: PathBuf,
        target: PathBuf,
        cargo: PathBuf,
        cargo_pin: String,
        git: PathBuf,
        git_pin: String,
        raw_path: std::ffi::OsString,
        executable_path: std::ffi::OsString,
    }

    fn prepare(cutoff: Instant) -> Result<Prepared> {
        let args: Vec<_> = env::args_os().skip(1).collect();
        let [repo, scratch, cargo, cargo_pin, git, git_pin, sysroot] = args.as_slice() else {
            anyhow::bail!("unexpected diagnostic args");
        };
        let (repo, scratch, cargo, git, sysroot) = (
            Path::new(repo),
            Path::new(scratch),
            Path::new(cargo),
            Path::new(git),
            Path::new(sysroot),
        );
        let cargo_pin = cargo_pin
            .to_str()
            .context("missing Cargo digest")?
            .to_owned();
        let git_pin = git_pin.to_str().context("missing Git digest")?.to_owned();
        ensure!(
            repo.is_absolute()
                && scratch.is_absolute()
                && !scratch.starts_with(repo)
                && !scratch.exists(),
            "scratch must be new and external to candidate"
        );
        pin(cargo, &cargo_pin)?;
        pin(git, &git_pin)?;
        binding(git, repo, cutoff)?;
        fs::create_dir(scratch)?;
        let tmp = scratch.join("b");
        fs::create_dir(&tmp)?;
        let target = scratch.join("cargo-target");
        let raw_path = env::var_os("PATH").context("missing reviewed PATH")?;
        let executable_path = env::join_paths(
            [
                target.join("debug/deps"),
                target.join("debug"),
                sysroot.join("lib/rustlib/x86_64-pc-windows-msvc/lib"),
            ]
            .into_iter()
            .chain(env::split_paths(&raw_path)),
        )?;
        Ok(Prepared {
            repo: repo.to_owned(),
            tmp,
            target,
            cargo: cargo.to_owned(),
            cargo_pin,
            git: git.to_owned(),
            git_pin,
            raw_path,
            executable_path,
        })
    }

    enum Harness {
        Green(String),
        Red(String),
        Unbound(String, i32),
    }

    fn harness(
        pre: &Prepared,
        name: &str,
        exe: &Path,
        digest: &str,
        cutoff: Instant,
    ) -> std::result::Result<Harness, Failure> {
        let package = pre.repo.join("crates/cockpit-agent");
        pin(exe, digest).map_err(|_| failure(Phase::List, "custody", None))?;
        let mut list = Command::new(exe);
        set_child_env(&mut list, &pre.tmp, &pre.target, &pre.executable_path);
        let listed = observe(
            list.current_dir(&package)
                .args(["--list", "--format", "terse"]),
            cutoff,
            256 * 1024,
        )
        .map_err(|error| capture_failure(Phase::List, error))?;
        let list_code = listed.status.code();
        pin(exe, digest).map_err(|_| failure(Phase::List, "custody", list_code))?;
        if !listed.status.success() {
            return Err(failure(Phase::List, "exit", list_code));
        }
        let roster = std::str::from_utf8(&listed.stdout)
            .ok()
            .and_then(parse_list)
            .filter(|_| listed.stderr.is_empty())
            .ok_or_else(|| failure(Phase::List, "unbound", list_code))?;
        let mut test = Command::new(exe);
        set_child_env(&mut test, &pre.tmp, &pre.target, &pre.executable_path);
        let output = observe(test.current_dir(&package), cutoff, 1024 * 1024)
            .map_err(|error| capture_failure(Phase::Test, error))?;
        let code = output
            .status
            .code()
            .ok_or_else(|| failure(Phase::Test, "unbound", None))?;
        pin(exe, digest).map_err(|_| failure(Phase::Test, "custody", Some(code)))?;
        let failed = std::str::from_utf8(&output.stdout)
            .ok()
            .and_then(|out| parse_result(out, &roster, code));
        let identity = format!(
            "windows_agent_roster v=2 candidate={C} tree={TREE} harness={name} pe_sha256={digest} count={} harness_exit={code}",
            roster.len()
        );
        let end = "cleanup=not_attested formal=false";
        match failed {
            Some(failed) if failed.is_empty() => {
                Ok(Harness::Green(format!("{identity} state=green {end}")))
            }
            Some(failed) if failed.len() <= 8 => Ok(Harness::Red(format!(
                "{identity} state=red failed_count={} failed={} {end}",
                failed.len(),
                failed.join(",")
            ))),
            _ => Ok(Harness::Unbound(
                format!("{identity} state=unbound {end}"),
                code,
            )),
        }
    }

    pub(super) fn run() -> std::result::Result<i32, Failure> {
        let cutoff = Instant::now() + Duration::from_secs(4500);
        let pre = prepare(cutoff).map_err(|_| failure(Phase::Prep, "custody", None))?;
        let mut compile = Command::new(&pre.cargo);
        set_child_env(&mut compile, &pre.tmp, &pre.target, &pre.raw_path);
        let result = observe(
            compile.current_dir(&pre.repo).args([
                "test",
                "--locked",
                "--offline",
                "-p",
                "cockpit-agent",
                "--all-targets",
                "--no-run",
                "--message-format=json",
            ]),
            cutoff,
            8 * 1024 * 1024,
        )
        .map_err(|error| capture_failure(Phase::Compile, error))?;
        pin(&pre.cargo, &pre.cargo_pin)
            .map_err(|_| failure(Phase::Compile, "custody", result.status.code()))?;
        if !result.status.success() {
            return Err(failure(Phase::Compile, "exit", result.status.code()));
        }
        let artifacts = artifact_roster(&result.stdout, &pre.repo, &pre.target)
            .map_err(|_| failure(Phase::Artifact, "unbound", result.status.code()))?;
        binding(&pre.git, &pre.repo, cutoff)
            .map_err(|_| failure(Phase::Artifact, "custody", result.status.code()))?;
        let mut statuses = Vec::new();
        let mut terminal = failure(Phase::Terminal, "green", Some(0));
        let mut exit = 0;
        for name in TARGETS {
            let (exe, digest) = &artifacts[name];
            match harness(&pre, name, exe, digest, cutoff) {
                Ok(Harness::Green(row)) => statuses.push(row),
                Ok(Harness::Red(row)) => {
                    statuses.push(row);
                    terminal = failure(Phase::Test, "red", Some(101));
                    exit = 1;
                    break;
                }
                Ok(Harness::Unbound(row, code)) => {
                    statuses.push(row);
                    terminal = failure(Phase::Terminal, "unbound", Some(code));
                    exit = 2;
                    break;
                }
                Err(error) => {
                    terminal = error;
                    exit = 2;
                    break;
                }
            }
        }
        pin(&pre.git, &pre.git_pin)
            .and_then(|_| binding(&pre.git, &pre.repo, cutoff))
            .map_err(|_| failure(Phase::Terminal, "custody", None))?;
        for row in &statuses {
            println!("{row}");
        }
        println!("{}", terminal.line());
        Ok(exit)
    }
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
fn main() {
    match native::run() {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            println!("{}", error.line());
            std::process::exit(2);
        }
    }
}

#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
fn main() {
    std::process::exit(2);
}
