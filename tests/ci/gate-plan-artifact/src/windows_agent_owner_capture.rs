#[cfg(any(windows, test))]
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

    #[derive(Debug, PartialEq, Eq)]
    pub(super) enum Frame<'a> {
        Red { index: usize, cases: Vec<&'a str> },
        Green,
        Unbound,
    }
    pub(super) fn attribute<'a>(
        input: &'a str,
        code: i32,
        rosters: &[std::collections::BTreeSet<&str>],
    ) -> Frame<'a> {
        if !matches!(code, 0 | 101) || rosters.is_empty() || !input.ends_with('\n') {
            return Frame::Unbound;
        }
        let mut start = 0;
        let mut end = 0;
        let mut seen = BTreeSet::new();
        let mut red = None;
        for line in input.split_inclusive('\n') {
            end += line.len();
            if !line.starts_with("test result: ") {
                continue;
            }
            if red.is_some() || seen.len() >= rosters.len() {
                return Frame::Unbound;
            }
            let frame = &input[start..end];
            start = end;
            let pass = line.starts_with("test result: ok. ");
            let failed = line.starts_with("test result: FAILED. ");
            if !(pass || failed) {
                return Frame::Unbound;
            }
            let mut matching = rosters.iter().enumerate().filter_map(|(index, roster)| {
                parse_result(frame, roster, if pass { 0 } else { 101 }).map(|cases| (index, cases))
            });
            let Some((index, cases)) = matching.next() else {
                return Frame::Unbound;
            };
            if matching.next().is_some() || !seen.insert(index) {
                return Frame::Unbound;
            }
            if failed {
                red = Some((index, cases));
            }
        }
        if !input[start..].trim().is_empty() {
            return Frame::Unbound;
        }
        match (code, red) {
            (0, None) if seen.len() == rosters.len() => Frame::Green,
            (101, Some((index, cases))) if !cases.is_empty() && cases.len() <= 8 => {
                Frame::Red { index, cases }
            }
            _ => Frame::Unbound,
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        const LIST: &str = "git::linked: test\nother: test\n";
        const RED: &str = "\nrunning 2 tests\ntest other ... ok\ntest git::linked ... FAILED\n\nfailures:\n\n---- git::linked stdout ----\nprivate ignored panic text\n\n\nfailures:\n    git::linked\n\ntest result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
        const GREEN: &str = "\nrunning 2 tests\ntest other ... ignored, reason\ntest git::linked ... ok\n\ntest result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.01s\n\n";

        #[test]
        fn cargo_owner_binds_complete_frame_not_names_alone() {
            let rosters = [
                parse_list(LIST).unwrap(),
                parse_list("git::linked: test\nsecond::name: test\n").unwrap(),
                parse_list("third::name: test\n").unwrap(),
            ];
            let prior = "running 1 test\ntest third::name ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
            let combined = format!("{prior}{RED}");
            assert_eq!(
                attribute(&combined, 101, &rosters),
                Frame::Red {
                    index: 0,
                    cases: vec!["git::linked"]
                }
            );
            assert_eq!(
                attribute(RED, 101, &[rosters[0].clone(), rosters[0].clone()]),
                Frame::Unbound
            );
            assert_eq!(attribute(&combined, 0, &rosters), Frame::Unbound);
            assert_eq!(
                attribute(&format!("{combined}{prior}"), 101, &rosters),
                Frame::Unbound
            );
            assert_eq!(
                attribute(&format!("{prior}{prior}{RED}"), 101, &rosters),
                Frame::Unbound
            );
            assert_eq!(attribute(GREEN, 0, &[rosters[0].clone()]), Frame::Green);
        }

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

#[cfg(windows)]
mod native {
    use super::roster::{Frame, attribute, owned_artifact_layout, parse_list};
    use crate::windows_owned_process::output_windows_command_until;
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
    const C: &str = "12089bfa627ce32c9159420337b071d27b69c71f";
    const TREE: &str = "20723ca5ff64387c0a76dbeb1665788dc8230f77";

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

    struct Artifact {
        name: String,
        exe: PathBuf,
        sha: String,
        roster: String,
    }

    fn matched_cmd(original: &Command, program: impl AsRef<std::ffi::OsStr>) -> Result<Command> {
        let mut cmd = Command::new(program);
        for (key, value) in original.get_envs() {
            if let Some(value) = value {
                cmd.env(key, value);
            } else {
                cmd.env_remove(key);
            }
        }
        cmd.current_dir(
            original
                .get_current_dir()
                .context("owner command requires source cwd")?,
        );
        Ok(cmd)
    }

    fn inventory(original: &Command, cutoff: Instant) -> Result<Vec<Artifact>> {
        let mut cargo = matched_cmd(original, "cargo")?;
        let root = original.get_current_dir().context("missing source cwd")?;
        let target = original
            .get_envs()
            .find_map(|(key, value)| {
                if key == "CARGO_TARGET_DIR" {
                    value
                } else {
                    None
                }
            })
            .map(Path::new)
            .context("missing owner target")?;
        let result = observe(
            cargo.args([
                "test",
                "--locked",
                "-p",
                "cockpit-agent",
                "--all-targets",
                "--no-run",
                "--message-format=json",
            ]),
            cutoff,
            8 * 1024 * 1024,
        )?;
        ensure!(result.status.success(), "Cargo inventory did not compile");
        let normal = artifact_roster(&result.stdout, root, target)?;
        let source = root.join("crates/cockpit-agent");
        let path = env::var_os("PATH").context("missing owner PATH")?;
        let rustc = PathBuf::from(env::var_os("RUSTC").context("missing pinned Rust")?);
        let sysroot = rustc
            .parent()
            .and_then(Path::parent)
            .context("missing pinned toolchain root")?;
        let loader_path = env::join_paths(
            [
                target.join("debug/deps"),
                target.join("debug"),
                sysroot.join("lib/rustlib/x86_64-pc-windows-msvc/lib"),
            ]
            .into_iter()
            .chain(env::split_paths(&path)),
        )?;
        let mut output = Vec::new();
        for (name, (exe, sha)) in normal {
            pin(&exe, &sha)?;
            let mut list = matched_cmd(original, &exe)?;
            let result = observe(
                list.current_dir(&source)
                    .env("PATH", &loader_path)
                    .args(["--list", "--format", "terse"]),
                cutoff,
                256 * 1024,
            )?;
            pin(&exe, &sha)?;
            ensure!(
                result.status.success() && result.stderr.is_empty(),
                "no reliable roster"
            );
            let roster = String::from_utf8(result.stdout)?;
            ensure!(parse_list(&roster).is_some(), "no positive roster");
            output.push(Artifact {
                name,
                exe,
                sha,
                roster,
            });
        }
        Ok(output)
    }

    pub(crate) fn run(original: &mut Command, cutoff: Instant, slots: usize) -> String {
        let start = format!(
            "windows_outcome_fix_owner_v1 candidate={C} tree={TREE} role=boundaries check=2 slots={slots}"
        );
        let ending = "cleanup=not_attested formal=false";
        // Prepare only evidence. No failed name is guessed if the inventory is unavailable.
        let inventory = inventory(original, cutoff);
        // The existing registered command (including warning runner and exact Cargo argv) is unchanged.
        let result = output_windows_command_until(
            original,
            cutoff,
            NonZeroUsize::new(4 * 1024 * 1024).unwrap(),
        );
        let Ok(result) = result else {
            let reason = match result.unwrap_err().kind() {
                io::ErrorKind::TimedOut => "deadline",
                io::ErrorKind::InvalidData => "capture_invalid",
                _ => "capture_io",
            };
            return format!("{start} wrapper_exit=none attribution={reason} {ending}");
        };
        let code = result
            .status
            .code()
            .map_or("none".to_owned(), |value| value.to_string());
        let Ok(artifacts) = inventory else {
            return format!(
                "{start} wrapper_exit={code} attribution=inventory_unavailable {ending}"
            );
        };
        if artifacts.iter().any(|x| pin(&x.exe, &x.sha).is_err()) {
            return format!("{start} wrapper_exit={code} attribution=pe_changed {ending}");
        }
        let Some(rosters) = artifacts
            .iter()
            .map(|x| parse_list(&x.roster))
            .collect::<Option<Vec<_>>>()
        else {
            return format!(
                "{start} wrapper_exit={code} attribution=inventory_unavailable {ending}"
            );
        };
        let finding = std::str::from_utf8(&result.stdout)
            .ok()
            .zip(result.status.code())
            .map_or(Frame::Unbound, |(s, code)| attribute(s, code, &rosters));
        const FIXED_CASE: &str =
            "linked_worktrees_share_exact_delivery_lock_without_blocking_another_wi";
        let named_green = artifacts
            .iter()
            .zip(&rosters)
            .filter(|(_, set)| set.contains(FIXED_CASE))
            .map(|(artifact, _)| artifact.name.as_str())
            .eq(["outcome_delivery"])
            && std::str::from_utf8(&result.stdout).ok().is_some_and(|out| {
                let expected = format!("test {FIXED_CASE} ... ok");
                out.lines().filter(|line| *line == expected).count() == 1
            });
        match finding {
            Frame::Green if named_green => format!(
                "{start} wrapper_exit={code} attribution=green harnesses={} case={FIXED_CASE} case_result=ok {ending}",
                artifacts.len()
            ),
            Frame::Green => {
                format!("{start} wrapper_exit={code} attribution=expected_case_unbound {ending}")
            }
            Frame::Unbound => {
                format!("{start} wrapper_exit={code} attribution=frame_unbound {ending}")
            }
            Frame::Red { index, cases } => {
                let bound = &artifacts[index];
                format!(
                    "{start} wrapper_exit={code} attribution=red harness={} pe_sha256={} roster_count={} failed_count={} failed={} {ending}",
                    bound.name,
                    bound.sha,
                    rosters[index].len(),
                    cases.len(),
                    cases.join(",")
                )
            }
        }
    }
}

#[cfg(windows)]
pub(super) use native::run as observe_owner;
