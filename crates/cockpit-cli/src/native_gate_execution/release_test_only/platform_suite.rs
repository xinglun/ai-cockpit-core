use super::LocalNativeRequest;
use anyhow::{Context, Result, ensure};
use cockpit_core::Digest;
use cockpit_release::release_native_test_lane::NativeReleaseTestLane;
use std::{
    env,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

const MAC_TOOLS: &[&str] = &[
    "ci-workflow-tools",
    "cockpit-ci-build-warning-runner",
    "cockpit-macos-cargo-child-observer",
    "cockpit-macos-cargo-observation-plan",
    "cockpit-macos-rustdoc-population",
];
const WINDOWS_TOOLS: &[&str] = &[
    "cockpit-windows-suite-aggregate.exe",
    "cockpit-ci-build-warning-runner.exe",
];

pub(super) fn execute(
    request: &LocalNativeRequest,
    lane: NativeReleaseTestLane,
    scratch: &Path,
    owner: Option<Instant>,
) -> Result<serde_json::Value> {
    let mac = lane.os() == "macos";
    let names = match lane.os() {
        "macos" => MAC_TOOLS,
        "windows" => WINDOWS_TOOLS,
        _ => anyhow::bail!("this lane uses the registered Linux workspace Gate owner"),
    };
    let directory = request
        .suite_tool_dir
        .as_ref()
        .context("approved platform tool directory missing")?;
    ensure!(
        directory.is_absolute()
            && directory.canonicalize()? == *directory
            && !directory.starts_with(&request.repo)
            && !directory.starts_with(scratch),
        "platform suite needs the fixed independently staged controller tools"
    );
    let pins = request
        .suite_tool_digests
        .as_deref()
        .context("approved platform tool digests missing")?
        .split(',')
        .collect::<Vec<_>>();
    ensure!(pins.len() == names.len(), "wrong fixed platform tool tuple");
    let files = names
        .iter()
        .map(|name| directory.join(name))
        .collect::<Vec<_>>();
    let verify = || -> Result<()> {
        for (file, expected) in files.iter().zip(&pins) {
            ensure!(
                file.canonicalize()? == *file
                    && std::fs::symlink_metadata(file)?.is_file()
                    && cockpit_release::manifest::sha256_file(file)? == *expected,
                "fixed platform suite tool differs from the approved digest"
            );
        }
        Ok(())
    };
    verify()?;
    let seconds = request
        .suite_budget_seconds
        .context("reviewed platform suite deadline missing")?;
    let mut command = Command::new(&files[0]);
    let path = native_path(request)?;
    let home = scratch.join("home");
    std::fs::create_dir(&home)?;
    command
        .env_clear()
        .current_dir(&request.repo)
        .env("PATH", path)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("TMPDIR", scratch)
        .env("TMP", scratch)
        .env("TEMP", scratch)
        .env("CARGO_HOME", &request.cargo_home)
        .env("CARGO_NET_OFFLINE", "true")
        .env(
            "RUSTC",
            crate::native_gate_execution::registered_test_environment::sibling_compiler(
                &request.cargo,
            ),
        );
    if mac {
        ensure!(
            (1..=7200).contains(&seconds),
            "unreviewed Mac suite job timeout"
        );
        command
            .args([
                "mac-observe-native-test-only",
                &request.head,
                &request.tree,
                lane.target(),
            ])
            .env("GITHUB_WORKSPACE", &request.repo)
            .env("RUNNER_TEMP", scratch)
            .env("CI_MAC_CARGO", &request.cargo)
            .env("CI_MAC_WARNING_RUNNER", &files[1])
            .env("CI_MAC_CHILD_OBSERVER", &files[2])
            .env("CI_MAC_PLAN", &files[3])
            .env("CI_MAC_POPULATION", &files[4]);
        for key in ["GITHUB_WORKFLOW_SHA", "GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT"] {
            command.env(
                key,
                env::var_os(key).context("Mac phase requires an existing owned job scope")?,
            );
        }
    } else {
        let workflow = request
            .windows_workflow
            .as_ref()
            .context("reviewed Windows CI workflow binding missing")?;
        let expected = request
            .windows_workflow_digest
            .as_deref()
            .context("reviewed Windows workflow digest missing")?;
        ensure!(
            !workflow.starts_with(&request.repo),
            "Windows budget must come from the reviewed controller workflow"
        );
        let workflow_bytes = cockpit_cli::release_cargo_configuration::read_diagnostic_regular(
            workflow.parent().context("Windows workflow root missing")?,
            workflow,
            1024 * 1024,
        )?;
        ensure!(
            Digest::sha256_bytes(&workflow_bytes).as_str() == expected,
            "Windows workflow bytes changed from the reviewed budget source"
        );
        let approved =
            cockpit_verification::workflow_structure::windows_native_suite_budget_seconds(
                std::str::from_utf8(&workflow_bytes)?,
            )
            .map_err(|error| anyhow::anyhow!("{error:?}"))?;
        ensure!(
            seconds == approved,
            "Windows suite cutoff differs from the reviewed source"
        );
        command
            .env("COCKPIT_TEMP_WINDOWS_PINNED_GIT_DIAGNOSTIC", "1")
            .arg("--observe-native-test-only")
            .arg(&request.repo)
            .arg(scratch)
            .args([
                request.head.as_str(),
                request.tree.as_str(),
                &seconds.to_string(),
            ]);
        for key in [
            "SystemRoot",
            "SystemDrive",
            "WINDIR",
            "INCLUDE",
            "LIB",
            "LIBPATH",
        ] {
            if let Some(value) = env::var_os(key) {
                command.env(key, value);
            }
        }
    };
    let deadline = super::phase_deadline(Duration::from_secs(seconds), owner)?;
    let maximum = usize::try_from(cockpit_verification::MAX_TASK_OUTPUT_CAPTURE_BYTES)?;
    let output = cockpit_agent::run_bounded_probe_until(command, deadline, maximum, maximum)?;
    if !mac
        && !output.status.success()
        && let Some(record) = output.status.code().and_then(
            cockpit_verification::workflow_structure::windows_native_checks::suite_failure::Failure::decode,
        )
        && let Some(line) = record.line()
    {
        eprintln!("{line}");
    }
    if !mac && let Some(row) = execution_attribution_row(&output.stderr) {
        eprintln!("{row}");
    }
    if !mac && let Some(rows) = execution_phase_rows(&output.stderr) {
        for row in rows {
            eprintln!("{row}");
        }
    }
    if !mac && let Some(row) = libtest_witness_row(&output.stderr) {
        eprintln!("{row}");
    }
    if !mac && let Some(rows) = fixture_validation_rows(&output.stderr) {
        for row in rows {
            eprintln!("{row}");
        }
    }
    if !mac {
        relay_pinned_git_rows(&output.stderr);
    }
    ensure!(
        output.status.success(),
        "existing native suite owner failed its own validation"
    );
    let stdout = std::str::from_utf8(&output.stdout)?;
    let (component, terminal) = if mac {
        let expected = format!(
            "mac_native_test_only class=local_phase_observation candidate={} tree={} target={} phases=6 formal_receipt=false",
            request.head,
            request.tree,
            lane.target()
        );
        ensure!(
            stdout.lines().filter(|line| *line == expected).count() == 1,
            "missing or repeated Mac wrapper terminal"
        );
        ("mac_workspace", expected)
    } else {
        ensure!(
            request.head == "afe3ba5f45dad1308f4b8791114126c6e6f408dc"
                && request.tree == "efb92486cf8d5ec95c0b795ec08b8a88d46647d6",
            "wrong exact Windows boundary candidate"
        );
        let expected = format!(
            "windows_composition_boundaries_test_only class=local_phase_observation candidate={} tree={} check=3 formal_receipt=false",
            request.head, request.tree
        );
        ensure!(
            stdout.lines().filter(|line| *line == expected).count() == 1,
            "missing or repeated scoped Windows boundary terminal"
        );
        ("windows_composition_boundaries", expected)
    };
    verify()?;
    Ok(serde_json::json!({
        "class": "local_existing_native_suite_observation",
        "suite": component,
        "terminalDigest": Digest::sha256_bytes(terminal.as_bytes()).as_str(),
        "stdoutDigest": Digest::sha256_bytes(&output.stdout).as_str(),
        "stderrDigest": Digest::sha256_bytes(&output.stderr).as_str(),
        "directExit": 0,
        "completeNativeGateLedger": false,
        "unmanagedDescendantsUnproved": mac,
    }))
}

pub(super) fn native_path(request: &LocalNativeRequest) -> Result<std::ffi::OsString> {
    let mut paths = vec![
        request
            .cargo
            .parent()
            .context("Cargo parent missing")?
            .to_path_buf(),
        request
            .git
            .parent()
            .context("Git parent missing")?
            .to_path_buf(),
    ];
    #[cfg(unix)]
    paths.extend([Path::new("/usr/bin").into(), Path::new("/bin").into()]);
    #[cfg(windows)]
    paths.push(super::windows_drive_path::canonical_exact(
        &std::path::PathBuf::from(env::var_os("SystemRoot").context("Windows SystemRoot missing")?)
            .join("System32"),
    )?);
    ensure!(
        paths
            .iter()
            .all(|path| path.is_absolute() && !path.starts_with(&request.repo)),
        "native suite path is not isolated from candidate sources"
    );
    for (name, approved) in [("cargo", &request.cargo), ("git", &request.git)] {
        let label = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let visible = paths.iter().find_map(|directory| {
            let file = directory.join(&label);
            file.is_file().then_some(file)
        });
        #[cfg(windows)]
        let visible = visible
            .as_deref()
            .map(super::windows_drive_path::canonical_exact)
            .transpose()?;
        ensure!(
            visible.as_ref() == Some(approved),
            "native suite executable search differs from the pinned tool: {name}"
        );
    }
    #[cfg(windows)]
    let paths = paths
        .iter()
        .map(|directory| super::windows_drive_path::path_for_search_directory(directory))
        .collect::<Result<Vec<_>>>()?;
    Ok(env::join_paths(paths)?)
}

fn execution_attribution_row(stderr: &[u8]) -> Option<&str> {
    const PREFIX: &str = "windows_execution_attribution_v1 stage=";
    let value = std::str::from_utf8(stderr).ok()?;
    if !value.ends_with('\n') {
        return None;
    }
    let mut rows = value.lines().filter(|row| row.starts_with(PREFIX));
    let row = rows.next()?;
    if rows.next().is_some() || row.len() > 4096 {
        return None;
    }
    let data = row.strip_prefix(PREFIX)?;
    if matches!(
        data,
        "passed exit=0 count=0 cases=none"
            | "compile exit=101 count=0 cases=none"
            | "unknown exit=unknown count=0 cases=none"
    ) {
        return Some(row);
    }
    let (count, cases) = data
        .strip_prefix("cases exit=101 count=")?
        .split_once(" cases=")?;
    if count.len() > 2 || count.starts_with('0') {
        return None;
    }
    let count = count.parse::<usize>().ok()?;
    if !(1..=27).contains(&count) {
        return None;
    }
    let mut names = std::collections::BTreeSet::new();
    for name in cases.split(',') {
        if name.len() > 144
            || !names.insert(name)
            || names.len() > 27
            || !name.split("::").all(|part| {
                part.as_bytes()
                    .first()
                    .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_')
                    && part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            })
        {
            return None;
        }
    }
    (names.len() == count).then_some(row)
}

fn execution_phase_rows(stderr: &[u8]) -> Option<Vec<&str>> {
    const PREFIX: &str = "windows_execution_phase_v1 scope=execution phase=";
    const ORDER: &[&str] = &[
        "checkout_root",
        "package_root",
        "source_before",
        "pkgid_capture",
        "pkgid_witness",
        "compile_capture",
        "compile_witness",
        "artifact_bind",
        "roster_capture",
        "artifact_before",
        "cargo_run_capture",
        "source_after",
        "artifact_after",
        "cargo_run_witness",
        "libtest_witness",
    ];
    let lines = std::str::from_utf8(stderr).ok()?;
    if !lines.ends_with('\n') {
        return None;
    }
    let mut result = Vec::with_capacity(ORDER.len() * 3);
    let mut position = 0;
    let mut open = false;
    let mut io = false;
    let mut detail = false;
    let mut blocked = false;
    for row in lines.lines().filter(|line| line.starts_with(PREFIX)) {
        let (phase, rest) = row.strip_prefix(PREFIX)?.split_once(" event=")?;
        if blocked || row.len() > 160 || *ORDER.get(position)? != phase {
            return None;
        }
        let (fact, os) = rest.split_once(" os=")?;
        let os_valid =
            os == "none" || (os.len() <= 11 && os.parse::<i32>().ok()?.to_string() == os);
        if !os_valid {
            return None;
        }
        match fact {
            "enter outcome=pending" if !open && os == "none" => {
                open = true;
                io = false;
                detail = false;
            }
            "exit outcome=observed" | "exit outcome=unconfirmed" if open && os == "none" => {
                blocked = fact == "exit outcome=unconfirmed";
                open = false;
                position += 1;
            }
            "detail outcome=timeout"
            | "detail outcome=other"
            | "detail outcome=invalid_data"
            | "detail outcome=invalid_input"
                if open && !detail && phase == "roster_capture" && os == "none" =>
            {
                detail = true;
            }
            "io outcome=timeout"
            | "io outcome=permission"
            | "io outcome=not_found"
            | "io outcome=invalid_input"
            | "io outcome=invalid_data"
            | "io outcome=broken_pipe"
            | "io outcome=other"
                if open && !io =>
            {
                io = true;
            }
            _ => return None,
        }
        result.push(row);
    }
    (!result.is_empty()).then_some(result)
}

fn libtest_witness_row(stderr: &[u8]) -> Option<&str> {
    const PREFIX: &str = "windows_libtest_witness_v1 child=";
    let all = std::str::from_utf8(stderr).ok()?;
    if !all.ends_with('\n') {
        return None;
    }
    let mut rows = all.lines().filter(|line| line.starts_with(PREFIX));
    let row = rows.next()?;
    if row.len() > 240 || rows.next().is_some() {
        return None;
    }
    let mut words = row.strip_prefix(PREFIX)?.split(' ');
    let child = words.next()?;
    if child != "unknown" && (child.len() > 11 || child.parse::<i32>().ok()?.to_string() != child) {
        return None;
    }
    let reason = words.next()?.strip_prefix("reject=")?;
    if !matches!(
        reason,
        "empty_stdout"
            | "missing_lf"
            | "invalid_utf8"
            | "valid"
            | "frame_malformed"
            | "pass_terminal"
            | "pass_counts"
            | "roster_mismatch"
            | "suite_count"
            | "byte_cap"
            | "line_count_cap"
            | "line_size_cap"
            | "verdict_cap"
            | "failed_terminal"
            | "name_count"
            | "name_shape"
            | "child_not_101"
            | "shared_unconfirmed"
            | "failure_counts"
    ) {
        return None;
    }
    for (key, limit) in [
        ("bytes=", 4 * 1024 * 1024),
        ("lines=", 4 * 1024 * 1024),
        ("verdicts=", 4 * 1024 * 1024),
        ("headers=", 4 * 1024 * 1024),
        ("footers=", 4 * 1024 * 1024),
        ("roster=", 256),
    ] {
        let number = words.next()?.strip_prefix(key)?;
        if number.len() > 7
            || number.parse::<usize>().ok()? > limit
            || !number.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
    }
    words.next().is_none().then_some(row)
}

fn fixture_validation_rows(stderr: &[u8]) -> Option<[&str; 2]> {
    const P: &str = "windows_fixture_validation_v1 target=";
    let text = std::str::from_utf8(stderr).ok()?;
    if !text.ends_with('\n') {
        return None;
    }
    let mut rows = text.lines().filter(|line| line.starts_with(P));
    let cost = rows.next()?;
    let execution = rows.next()?;
    if rows.next().is_some() {
        return None;
    }
    let c = cost
        .strip_prefix(P)?
        .strip_prefix("cost_observation state=")?;
    let e = execution
        .strip_prefix(P)?
        .strip_prefix("execution state=")?;
    fn known_failure(s: &str) -> bool {
        let Some(code) = s
            .strip_prefix("failed exit=")
            .and_then(|v| v.strip_suffix(" count=unknown"))
        else {
            return false;
        };
        code.parse::<u16>()
            .is_ok_and(|n| n > 0 && n.to_string() == code)
    }
    if c == "unknown exit=unknown count=unknown" {
        return (e == "not_run exit=unknown count=unknown").then_some([cost, execution]);
    }
    (matches!(c, "passed exit=0 count=6") || known_failure(c))
        .then_some(())
        .filter(|_| {
            matches!(
                e,
                "passed exit=0 count=unknown" | "unknown exit=unknown count=unknown"
            ) || known_failure(e)
        })?;
    Some([cost, execution])
}

fn relay_pinned_git_rows(bytes: &[u8]) {
    let finite = |text: &str| {
        matches!(
            text,
            "empty"
                | "complete"
                | "partial"
                | "invalid"
                | "child_unknown"
                | "shape"
                | "marker_count"
                | "frame"
                | "timeout"
                | "io"
                | "stdout"
                | "stderr"
                | "ambiguous"
                | "no_frame"
                | "terminal_rejected"
                | "marker_rejected"
                | "marker_duplicate"
                | "marker_outside"
                | "passed"
                | "failed"
                | "unknown"
                | "not_found"
                | "found"
                | "exit_zero_and_one"
        )
    };
    let integer = |text: &str| text.parse::<i32>().is_ok_and(|n| n.to_string() == text);
    let validate = |row: &str| -> Option<String> {
        if row.len() > 176 {
            return None;
        }
        if let Some((phase, event)) = windows_git_marker_key(row) {
            return Some(format!("phase_{phase}_{event}"));
        }
        let mut fields = row.split(' ');
        let prefix = fields.next()?;
        let first = fields.next()?;
        let second = fields.next()?;
        let third = fields.next();
        match prefix {
            "windows_git_frame_v2"
                if matches!(first, "stream=stdout" | "stream=stderr")
                    && second.strip_prefix("state=").is_some_and(finite) =>
            {
                let mut rest = third.into_iter().chain(fields);
                for key in [
                    "bytes=",
                    "starts=",
                    "verdicts=",
                    "sections=",
                    "footers=",
                    "markers=",
                ] {
                    if !rest
                        .next()?
                        .strip_prefix(key)?
                        .parse::<u32>()
                        .is_ok_and(|n| n <= 1_048_576)
                    {
                        return None;
                    }
                }
                rest.next().is_none().then(|| format!("frame_{first}"))
            }
            "windows_git_frame_detail_v2"
                if matches!(first, "stream=stdout" | "stream=stderr")
                    && second.strip_prefix("state=").is_some_and(finite)
                    && third.is_none() =>
            {
                Some(format!("detail_{first}"))
            }
            "windows_git_relay_v2"
                if first.strip_prefix("state=").is_some_and(finite)
                    && second
                        .strip_prefix("child=")
                        .is_some_and(|n| n == "unknown" || integer(n))
                    && third?
                        .strip_prefix("accepted=")?
                        .parse::<u8>()
                        .is_ok_and(|n| n <= 15)
                    && fields.next().is_none() =>
            {
                Some("relay".into())
            }
            "windows_fixture_tool_v1"
                if matches!(
                    first,
                    "tool=true" | "tool=false" | "tool=rust_fixture" | "tool=pinned_git_control"
                ) && second.strip_prefix("state=").is_some_and(finite)
                    && third.is_none() =>
            {
                Some(first.into())
            }
            _ => None,
        }
    };
    let Some(text) = std::str::from_utf8(bytes)
        .ok()
        .filter(|text| text.ends_with('\n'))
    else {
        eprintln!("windows_git_outer_v2 state=capture_rejected count=0");
        return;
    };
    let rows = text
        .lines()
        .filter(|row| {
            ["windows_git_", "windows_fixture_tool_v1 "]
                .iter()
                .any(|prefix| row.starts_with(*prefix))
        })
        .take(25)
        .collect::<Vec<_>>();
    let mut keys = std::collections::BTreeSet::new();
    if rows.len() > 24
        || rows
            .iter()
            .any(|row| !validate(row).is_some_and(|key| keys.insert(key)))
    {
        eprintln!(
            "windows_git_outer_v2 state=rows_rejected count={}",
            rows.len()
        );
        return;
    }
    eprintln!(
        "windows_git_outer_v2 state={} count={}",
        if rows.is_empty() {
            "no_rows"
        } else {
            "relayed"
        },
        rows.len()
    );
    for row in rows {
        eprintln!("{row}");
    }
}
fn windows_git_marker_key(row: &str) -> Option<(&str, &str)> {
    if row.len() > 164 {
        return None;
    }
    let (phase, detail) = row
        .strip_prefix("windows_git_probe_v2 phase=")?
        .split_once(" state=")?;
    let code = |value: &str| {
        value == "unknown" || value.parse::<i32>().is_ok_and(|n| n.to_string() == value)
    };
    let event = match (phase, detail) {
        ("locate" | "git_parent" | "tmp" | "pinned_only" | "pinned_cwd", "enter") => "enter",
        ("locate" | "git_parent" | "tmp", "ok") => "terminal",
        ("utf8", "ok" | "invalid")
        | ("first_path" | "parent_input" | "basename", "ok" | "missing") => "terminal",
        ("pinned_only" | "pinned_cwd", "executor_error" | "no_record") => "terminal",
        ("locate_exit", rest) if rest.strip_prefix("exit code=").is_some_and(code) => "terminal",
        ("locate" | "git_parent" | "tmp", rest)
            if rest.strip_prefix("io code=").is_some_and(code) =>
        {
            "terminal"
        }
        ("pinned_only" | "pinned_cwd", rest) => {
            let mut fields = rest.strip_prefix("observed ")?.split(' ');
            for key in ["spawned=", "passed=", "timeout=", "uncertain="] {
                if !matches!(fields.next()?.strip_prefix(key)?, "true" | "false") {
                    return None;
                }
            }
            if !code(fields.next()?.strip_prefix("code=")?) || fields.next().is_some() {
                return None;
            }
            "terminal"
        }
        _ => return None,
    };
    Some((phase, event))
}
