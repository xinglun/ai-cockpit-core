pub(super) use super::benchmark_io::*;
use super::*;
use std::time::Duration;
pub fn git(repo: &Path, args: &[&str]) -> Result<Option<Vec<u8>>> {
    let out = capture(
        Command::new("git").arg("-C").arg(repo).args(args),
        Duration::from_secs(60),
    )?;
    Ok(out.status.success().then_some(out.stdout))
}

pub fn os_field(arg: &str) -> String {
    text(Command::new("uname").arg(arg)).unwrap_or_default()
}
pub fn host() -> (Value, Value) {
    let system = os_field("-s");
    let release = os_field("-r");
    let machine = os_field("-m");
    let mut processor = os_field("-p");
    if processor == "unknown" {
        processor.clear();
    }
    let display_processor = if processor == machine { "" } else { &processor };
    let mut parts = vec![
        system.clone(),
        release.clone(),
        machine.clone(),
        display_processor.into(),
    ];
    if system == "Linux" {
        let libc = text(Command::new("getconf").arg("GNU_LIBC_VERSION"))
            .unwrap_or_default()
            .replace(' ', "");
        parts.extend(["with".into(), libc]);
    } else {
        if system == "Darwin"
            && let Some(version) = text(Command::new("sw_vers").arg("-productVersion"))
        {
            parts[0] = "macOS".into();
            parts[1] = version;
        }
        parts.push(format!("{}bit", usize::BITS));
    }
    let platform = parts
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .replace(' ', "_");
    let cpu =
        text(Command::new("getconf").arg("_NPROCESSORS_ONLN")).and_then(|s| s.parse::<u64>().ok());
    (
        json!({"system":system,"release":release,"platform":platform}),
        json!({"name":machine,"processor":processor,"cpuCount":cpu}),
    )
}
pub fn filesystem(repo: &Path, system: &str) -> Value {
    filesystem_with(repo, system, |cmd| capture(cmd, Duration::from_secs(30)))
}

fn filesystem_with(
    repo: &Path,
    system: &str,
    mut run: impl FnMut(&mut Command) -> std::io::Result<std::process::Output>,
) -> Value {
    let mut text = |cmd: &mut Command| {
        let result = run(cmd).ok()?;
        result
            .status
            .success()
            .then(|| String::from_utf8_lossy(&result.stdout).trim().to_owned())
    };
    let bad = |reason: &str| json!({"available":false,"type":null,"reason":reason});
    let valid = |s: &String| !matches!(s.as_str(), "" | "/" | "?" | "unknown");
    let value = match system {
        "Linux" => text(Command::new("stat").args(["-f", "-c", "%T"]).arg(repo)),
        "Darwin" => text(Command::new("stat").args(["-f", "%Sd"]).arg(repo))
            .filter(valid)
            .and_then(|s| text(Command::new("diskutil").arg("info").arg(s)))
            .and_then(|s| {
                ["Type (Bundle):", "File System Personality:"]
                    .iter()
                    .find_map(|key| {
                        s.lines().find_map(|line| {
                            line.trim()
                                .strip_prefix(key)
                                .map(str::trim)
                                .filter(|v| v.split_whitespace().count() == 1)
                                .map(str::to_string)
                        })
                    })
            }),
        _ => return bad("platform_filesystem_type_unsupported"),
    };
    value.filter(valid).map_or_else(
        || bad("filesystem_type_unavailable"),
        |v| json!({"available":true,"type":v}),
    )
}

fn history_count(root: &Path) -> usize {
    if !root.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return 0;
    }
    let mut pending = vec![root.to_path_buf()];
    let mut count = 0;
    while let Some(dir) = pending.pop() {
        if let Ok(entries) = fs::read_dir(dir) {
            for e in entries.flatten() {
                if let Ok(kind) = e.file_type() {
                    if kind.is_dir() {
                        pending.push(e.path());
                    } else if kind.is_file()
                        && e.file_name().to_string_lossy().ends_with(".contract.json")
                    {
                        count += 1
                    }
                }
            }
        }
    }
    count
}

pub fn repository(repo: &Path, calls: &mut usize) -> Result<Value> {
    let mut query = |args: &[&str]| {
        *calls += 1;
        git(repo, args)
    };
    let mut field = |args: &[&str]| -> Result<Option<String>> {
        Ok(query(args)?
            .filter(|v| !v.is_empty())
            .map(|v| String::from_utf8_lossy(&v).trim().into()))
    };
    let head = field(&["rev-parse", "--verify", "HEAD"])?;
    let branch = field(&["branch", "--show-current"])?;
    let status =
        query(&["status", "--porcelain=v1", "--untracked-files=all", "-z"])?.unwrap_or_default();
    let tracked = query(&["ls-files", "-z"])?.unwrap_or_default();
    let paths = tracked
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>();
    let mut bytes = Some(0u64);
    for path in &paths {
        #[cfg(unix)]
        let p: &std::ffi::OsStr = std::os::unix::ffi::OsStrExt::from_bytes(path);
        #[cfg(not(unix))]
        let p = std::str::from_utf8(path)?;
        bytes = bytes
            .zip(repo.join(p).metadata().ok())
            .map(|(n, m)| n + m.len());
    }
    let changed = status
        .split(|b| *b == 0)
        .filter(|s| s.get(2) == Some(&b' '))
        .map(|s| {
            #[cfg(unix)]
            {
                use std::os::unix::ffi::OsStrExt;
                PathBuf::from(std::ffi::OsStr::from_bytes(&s[3..]))
            }
            #[cfg(not(unix))]
            {
                PathBuf::from(String::from_utf8_lossy(&s[3..]).into_owned())
            }
        })
        .collect::<Vec<_>>();
    let large = changed.iter().any(|p| {
        repo.join(p)
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() >= 1024 * 1024)
    });
    let changed_paths: Vec<_> = changed.iter().map(|p| p.to_string_lossy()).collect();
    Ok(
        json!({"head":head,"branch":branch,"dirty":!status.is_empty(),"changedPathCount":changed.len(),"largeChangedFile":large,
        "historicalWorkItemCount":history_count(&repo.join(".ai/work-items/archive")),"trackedFileCount":paths.len(),
        "trackedBytes":bytes,"trackedBytesAvailable":bytes.is_some(),"trackedBytesUnavailableReason":bytes.is_none().then_some("path_changed_during_metadata_scan"),"changedPaths":changed_paths}),
    )
}
pub fn toolchain() -> Value {
    let mut result = json!({});
    for (name, program, arg) in [
        ("rustcVersion", "rustc", "--version"),
        ("rustcVerbose", "rustc", "-vV"),
        ("cargoVersion", "cargo", "--version"),
    ] {
        result[name] = match capture(Command::new(program).arg(arg), Duration::from_secs(30)) {
            Err(e) => unavailable(exception(&e)),
            Ok(o) if !o.status.success() => unavailable(format!("exit:{}", code(o.status))),
            Ok(o) => json!({"available":true,"value":String::from_utf8_lossy(&o.stdout).trim()}),
        }
    }
    result["rustupToolchain"] = std::env::var("RUSTUP_TOOLCHAIN")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| {
            text(Command::new("rustup").args(["show", "active-toolchain"]))
                .and_then(|s| s.split_whitespace().next().map(str::to_owned))
        })
        .map_or_else(
            || unavailable("active_toolchain_unavailable"),
            |s| json!({"available":true,"value":s}),
        );
    result
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{ExitStatus, Output};

    fn response(code: i32, stdout: &str) -> Output {
        Output {
            status: ExitStatus::from_raw(code << 8),
            stdout: stdout.as_bytes().into(),
            stderr: vec![],
        }
    }

    #[test]
    fn darwin_queries_the_device_then_volume_type() {
        for (metadata, expected) in [
            ("  Type (Bundle):    apfs\n", "apfs"),
            ("  File System Personality:    APFS\n", "APFS"),
        ] {
            let mut calls = vec![];
            let v = filesystem_with(Path::new("/repo"), "Darwin", |cmd| {
                let argv: Vec<_> = std::iter::once(cmd.get_program())
                    .chain(cmd.get_args())
                    .map(|s| s.to_string_lossy().into_owned())
                    .collect();
                calls.push(argv);
                Ok(response(
                    0,
                    if calls.len() == 1 {
                        "disk3s5\n"
                    } else {
                        metadata
                    },
                ))
            });
            assert_eq!(
                calls,
                vec![
                    vec!["stat", "-f", "%Sd", "/repo"],
                    vec!["diskutil", "info", "disk3s5"]
                ]
            );
            assert_eq!(v, json!({"available":true,"type":expected}));
        }
    }
    #[test]
    fn linux_uses_gnu_stat() {
        let v = filesystem_with(Path::new("/repo"), "Linux", |cmd| {
            assert_eq!(cmd.get_program(), "stat");
            assert_eq!(
                cmd.get_args().collect::<Vec<_>>(),
                ["-f", "-c", "%T", "/repo"]
            );
            Ok(response(0, "overlay\n"))
        });
        assert_eq!(v, json!({"available":true,"type":"overlay"}));
    }
    #[test]
    fn failure_and_timeout_stay_unavailable() {
        let expected =
            json!({"available":false,"type":null,"reason":"filesystem_type_unavailable"});
        assert_eq!(
            filesystem_with(Path::new("/repo"), "Darwin", |_| Ok(response(1, ""))),
            expected
        );
        assert_eq!(
            filesystem_with(Path::new("/repo"), "Linux", |_| Err(
                io::ErrorKind::TimedOut.into()
            )),
            expected
        );
    }
    #[test]
    fn unsupported_platform_runs_no_tool() {
        let v = filesystem_with(Path::new("/repo"), "Plan9", |_| panic!("unexpected probe"));
        assert_eq!(
            v,
            json!({"available":false,"type":null,"reason":"platform_filesystem_type_unsupported"})
        );
    }
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn changed_file_metadata_uses_original_unix_path_bytes() {
        use std::os::unix::ffi::OsStrExt;

        assert_changed_file_metadata(std::ffi::OsStr::from_bytes(b"sample-\xff.dat"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn changed_file_metadata_handles_multibyte_names_on_macos() {
        assert_changed_file_metadata(std::ffi::OsStr::new("sample-雪 \tdata.dat"));
    }

    fn assert_changed_file_metadata(filename: &std::ffi::OsStr) {
        let repo = tempfile::tempdir().unwrap();
        assert!(
            Command::new("git")
                .args(["init", "-q"])
                .current_dir(repo.path())
                .status()
                .unwrap()
                .success()
        );
        let file = fs::File::create(repo.path().join(filename)).unwrap();
        file.set_len(1024 * 1024).unwrap();

        let report = repository(repo.path(), &mut 0).unwrap();
        assert_eq!(report["changedPathCount"], 1);
        assert_eq!(report["changedPaths"], json!([filename.to_string_lossy()]));
        assert_eq!(report["largeChangedFile"], true);
    }

    #[test]
    fn nested_archived_contracts_are_counted() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir_all(root.join("2026/batch")).unwrap();
        for p in [
            "root.contract.json",
            "2026/one.contract.json",
            "2026/batch/two.contract.json",
            "2026/not-a-contract.json",
        ] {
            fs::write(root.join(p), "{}").unwrap();
        }
        assert_eq!(history_count(root), 3);
    }
}
