use super::verification_diagnostic::{
    Context as DiagnosticContext, NativeEvidence, save_win_native_component, save_windows_phase,
    without_workflow_credentials,
};
use super::windows_local_slots::{WindowsRole, execute};
use super::windows_native_checks::{
    CHECKS, has_locked_cargo_options, verify_exclusive_repository_roster,
};
use crate::test_git_environment;
use anyhow::{Context, Result, ensure};
use std::ffi::OsString;
use std::num::NonZeroUsize;
use std::path::Path;
use std::process::Command;
use std::{env, fs, thread};

const WINDOWS_GIT_PATH_GATE: &str = "ci_windows_native_git_path";
const WINDOWS_GIT_PATH_MANIFEST_PATH: &str = "tests/ci/repository_gate_manifest.json";
const WINDOWS_GIT_PATH_MANIFEST: &[u8] = include_bytes!("../../repository_gate_manifest.json");
const MAX_WINDOWS_GATE_MANIFEST_BYTES: usize = 1024 * 1024;

const EXCLUSIVE_REPOSITORY_TEST: &str = concat!(
    "governance::runtime::qualified_local::capacity_native_tests::",
    "fresh_authorized_children_share_a_real_capacity_send_after_real_bootstrap"
);
const MAX_REPOSITORY_TEST_ROSTER_BYTES: usize = 1024 * 1024;

fn git_manifest_row(manifest: &[u8]) -> Result<serde_json::Value> {
    ensure!(
        manifest.len() <= MAX_WINDOWS_GATE_MANIFEST_BYTES,
        "Windows Gate manifest exceeds the source observation bound"
    );
    let manifest: serde_json::Value =
        serde_json::from_slice(manifest).context("read the exact Windows Gate manifest")?;
    let mut rows = manifest["gates"]
        .as_array()
        .context("Windows Gate manifest excludes its Gate registry")?
        .iter()
        .filter(|row| row["id"] == WINDOWS_GIT_PATH_GATE);
    let row = rows
        .next()
        .context("Windows Git path Gate is unregistered")?;
    ensure!(
        rows.next().is_none(),
        "Windows Git path Gate registration is ambiguous"
    );
    Ok(row.clone())
}

fn registered_git_path_command(controller: &[u8], candidate: &[u8]) -> Result<Vec<String>> {
    let row = git_manifest_row(controller)?;
    ensure!(
        row == git_manifest_row(candidate)?,
        "Windows Git path Gate differs between reviewed controller and tested source"
    );
    let argv: Vec<String> = serde_json::from_value(row["command"].clone())
        .context("Windows Git path Gate lacks Rust arguments")?;
    let prefix = [
        "cargo",
        "test",
        "--locked",
        "--offline",
        "-p",
        "cockpit-repository",
        "--lib",
        "--",
        "--exact",
        "--test-threads=1",
    ];
    ensure!(
        argv.len() == prefix.len() + 1
            && argv
                .iter()
                .zip(prefix)
                .all(|(actual, expected)| actual == expected)
            && argv.last().is_some_and(|name| {
                !name.is_empty()
                    && name.len() <= 160
                    && name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                    && name
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"_:".contains(&byte))
            }),
        "Windows Git path Gate must be one exact locked offline Rust fixture"
    );
    Ok(argv)
}

fn checkout_git_command(repo: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(repo)
        .env_remove("GIT_DIR")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env_remove("GIT_NAMESPACE")
        .env("GIT_NO_LAZY_FETCH", "1")
        .args(["--no-replace-objects", "--literal-pathspecs"]);
    command
}

fn committed_git_path_manifest(repo: &Path, revision: &str) -> Result<Vec<u8>> {
    let full_oid = |value: &str| {
        cockpit_release_platform_verifier::shared_lower_hex::has_width(value, &[40, 64])
    };
    ensure!(
        full_oid(revision),
        "Windows Gate tested revision is not exact"
    );
    let git = |argv: &[&str]| checkout_git_command(repo).args(argv).output();
    let tree = git(&[
        "ls-tree",
        "-lz",
        revision,
        "--",
        WINDOWS_GIT_PATH_MANIFEST_PATH,
    ])?;
    ensure!(
        tree.status.success(),
        "read committed Windows Gate tree entry"
    );
    let entry = std::str::from_utf8(&tree.stdout)?
        .strip_suffix('\0')
        .context("Windows Gate requires one committed tree entry")?;
    let (metadata, path) = entry
        .split_once('\t')
        .context("Windows Gate manifest has no committed path")?;
    ensure!(
        path == WINDOWS_GIT_PATH_MANIFEST_PATH,
        "Windows Gate tree entry scope mismatch"
    );
    let fields = metadata.split_ascii_whitespace().collect::<Vec<_>>();
    let ["100644", "blob", object, size] = fields.as_slice() else {
        anyhow::bail!("Windows Gate manifest must be a committed regular file");
    };
    let size = size.parse::<usize>()?;
    ensure!(
        full_oid(object) && (1..=MAX_WINDOWS_GATE_MANIFEST_BYTES).contains(&size),
        "Windows Gate manifest object or size is unbound"
    );
    let bytes = git(&["cat-file", "blob", object])?;
    ensure!(
        bytes.status.success() && bytes.stdout.len() == size,
        "Windows Gate committed blob did not match the observed size"
    );
    Ok(bytes.stdout)
}

fn windows_root_fetch_command(repo: &Path, temporary: &Path) -> Command {
    let mut command = Command::new("cargo");
    command
        .current_dir(temporary)
        .env("TMP", temporary)
        .env("TEMP", temporary)
        .env("TMPDIR", temporary)
        .args(["fetch", "--locked", "--manifest-path"])
        .arg(repo.join("Cargo.toml"))
        .args(["--target", "x86_64-pc-windows-msvc"]);
    command
}

fn run_git_path_gate(
    repo: &Path,
    scratch: &Path,
    runner: &Path,
    cargo_jobs: &OsString,
    revision: &str,
    initial: Option<&serde_json::Value>,
) -> Result<()> {
    let recheck_source = || {
        if initial.is_some() {
            ensure_current_git_source(repo)
        } else {
            ensure_tested_git_source(repo, revision)
        }
    };
    let manifest = committed_git_path_manifest(repo, revision)?;
    let argv = registered_git_path_command(WINDOWS_GIT_PATH_MANIFEST, &manifest)?;
    let temporary = scratch.join("g");
    fs::create_dir(&temporary)?;
    println!("Windows Gate {WINDOWS_GIT_PATH_GATE}: preparing locked dependencies ({revision})");
    let mut fetch = windows_root_fetch_command(repo, &temporary);
    if initial.is_none() {
        without_workflow_credentials(&mut fetch);
    }
    let fetched = fetch
        .status()
        .context("could not prepare locked root dependencies for the Windows Git path Gate")?;
    ensure!(
        fetched.success(),
        "Windows Gate {WINDOWS_GIT_PATH_GATE}: locked dependency preparation failed ({revision}, {fetched})"
    );
    recheck_source()?;
    let mut command = Command::new(runner);
    command
        .current_dir(repo)
        .args(["check-command", "--require-test-result", "--"])
        .args(argv)
        .env("CARGO_TARGET_DIR", scratch.join("shard-0/cargo-target"))
        .env("CARGO_BUILD_JOBS", cargo_jobs)
        .env("TMP", &temporary)
        .env("TEMP", &temporary)
        .env("TMPDIR", &temporary)
        .env_remove("GIT_CONFIG")
        .env_remove("GIT_CONFIG_COUNT")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .envs(test_git_environment::isolated_git_config());
    if initial.is_none() {
        without_workflow_credentials(&mut command);
    }
    println!("Windows Gate {WINDOWS_GIT_PATH_GATE}: started ({revision})");
    let result = command
        .status()
        .context("could not start the Windows Git path Gate")?;
    ensure!(
        result.success(),
        "Windows Gate {WINDOWS_GIT_PATH_GATE}: failed ({revision}, {result})"
    );
    recheck_source()?;
    if let Some(initial) = initial {
        let after = super::windows_suite_aggregation::current_local_binding(&repo.join("target"))
            .map_err(|error| anyhow::anyhow!(error.to_string()))?;
        ensure!(
            after == *initial,
            "Windows Git path Gate source binding changed"
        );
    }
    println!("Windows Gate {WINDOWS_GIT_PATH_GATE}: passed ({revision})");
    Ok(())
}

impl WindowsRole {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Boundaries => "boundaries",
            Self::RepositoryLifecycle => "repository-library-lifecycle",
            Self::RepositoryRemaining => "repository-library-remaining",
        }
    }

    fn scratch_component(self) -> &'static str {
        match self {
            Self::Boundaries => "b",
            Self::RepositoryLifecycle => "l",
            Self::RepositoryRemaining => "r",
        }
    }

    fn parse(s: &str) -> Result<Self> {
        match s {
            "boundaries" => Ok(Self::Boundaries),
            "repository-library-lifecycle" => Ok(Self::RepositoryLifecycle),
            "repository-library-remaining" => Ok(Self::RepositoryRemaining),
            _ => anyhow::bail!("unknown Windows native suite: {s}"),
        }
    }
}

fn native_slots(cpu: usize, available_memory_mib: Option<u64>) -> NonZeroUsize {
    let by_cpu = (cpu / 2).max(1);
    let by_memory = available_memory_mib.map_or(1, |mib| if mib >= 8192 { 2 } else { 1 });
    NonZeroUsize::new(by_cpu.min(by_memory)).unwrap_or(NonZeroUsize::MIN)
}

fn available_memory_mib() -> Option<u64> {
    let shell = std::path::PathBuf::from(env::var_os("SystemRoot")?)
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let result = Command::new(shell)
        .args(["-NoProfile", "-NonInteractive", "-Command", "(Get-CimInstance -ClassName Win32_OperatingSystem -ErrorAction Stop).FreePhysicalMemory"])
        .output()
        .ok()?;
    if !result.status.success() {
        return None;
    }
    let value = String::from_utf8(result.stdout).ok()?;
    Some(value.trim().parse::<u64>().ok()? / 1024)
}

fn ensure_current_git_source(repo: &Path) -> Result<()> {
    ensure_tested_git_source(repo, &env::var("GITHUB_SHA")?)
}

fn ensure_tested_git_source(repo: &Path, tested: &str) -> Result<()> {
    let head = Command::new("git")
        .args(["rev-parse", "--verify", "HEAD"])
        .current_dir(repo)
        .output()?;
    ensure!(
        head.status.success() && String::from_utf8(head.stdout)?.trim() == tested,
        "Windows native shard source changed from the exact tested candidate"
    );
    let tracked = Command::new("git")
        .args(["status", "--porcelain=v1", "--untracked-files=no"])
        .current_dir(repo)
        .output()?;
    ensure!(
        tracked.status.success() && tracked.stdout.is_empty(),
        "Windows native shard tracked source differs from the tested candidate"
    );
    Ok(())
}

pub(super) fn run() -> Result<()> {
    let suites = super::windows_suite_aggregation::selected_suites()
        .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    let roles = suites
        .iter()
        .map(|s| WindowsRole::parse(s))
        .collect::<Result<Vec<_>>>()?;
    let repo =
        fs::canonicalize(env::var_os("GITHUB_WORKSPACE").context("missing Windows source root")?)?;
    ensure_current_git_source(&repo)?;
    let target = repo.join("target");
    let initial = super::windows_suite_aggregation::current_local_binding(&target)
        .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    let result_root = target.join("windows-local-role-receipts");
    ensure!(
        !result_root.exists(),
        "native Windows receipts already exist for this attempt"
    );
    let revision = initial["testedRevision"]
        .as_str()
        .context("Windows Git path Gate lacks an exact tested source")?;
    run_owned_native_checks(&repo, &roles, revision, Some(&initial), None, None)?;
    ensure_current_git_source(&repo)?;
    let current = super::windows_suite_aggregation::current_local_binding(&target)
        .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    ensure!(
        current == initial,
        "Windows native binding changed while running local suites"
    );
    fs::create_dir(&result_root)?;
    for suite in suites {
        let role = result_root.join(&suite);
        fs::create_dir(&role)?;
        let receipt = super::windows_suite_aggregation::bound_suite_receipt(&suite, &current)
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
        serde_json::to_writer_pretty(
            fs::File::create_new(role.join("ci-revision-binding.json"))?,
            &current,
        )?;
        serde_json::to_writer_pretty(
            fs::File::create_new(role.join("windows-suite-result.json"))?,
            &receipt,
        )?;
    }
    Ok(())
}

fn ensure_diagnostic_source(repo: &Path, revision: &str) -> Result<()> {
    ensure_tested_git_source(repo, revision)?;
    ensure_plain_diagnostic_checkout(repo)
}

fn ensure_plain_diagnostic_checkout(repo: &Path) -> Result<()> {
    let check = |arguments: &[&str]| -> std::io::Result<std::process::Output> {
        let mut command = Command::new("git");
        without_workflow_credentials(&mut command);
        command
            .current_dir(repo)
            .arg("--no-replace-objects")
            .args(arguments)
            .output()
    };
    let status = check(&["status", "--porcelain=v1", "--untracked-files=all"])?;
    ensure!(
        status.status.success() && status.stdout.is_empty(),
        "native diagnostic source includes untracked or changed files"
    );
    let headers = check(&[
        "config",
        "--local",
        "--name-only",
        "--get-regexp",
        r"^http\..*\.extraheader$",
    ])?;
    ensure!(
        headers.status.code() == Some(1) && headers.stdout.is_empty(),
        "native diagnostic checkout must not retain an authenticated Git header"
    );
    Ok(())
}

const REVIEWED_READER_TREE: &str = "01e870560b5a33cff0cc111d5ab900725f46ac94";
const READER_REVIEW_PATHS: [&str; 4] = [
    "tests/ci/guardrail/reviews/baseline-e27109b.md",
    "tests/ci/guardrail/reviews/linux-test-fixes.md",
    "tests/ci/guardrail/reviews/ordinary-audit-subtotal-aggregation-content.md",
    "tests/ci/guardrail/reviews/ordinary-audit-subtotal-aggregation.md",
];
const MAX_READER_INPUT_BYTES: usize = 1024 * 1024;

fn reader_bytes_digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

fn reader_git_bytes(repo: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let mut command = checkout_git_command(repo);
    without_workflow_credentials(&mut command);
    for (key, _) in env::vars_os() {
        let name = key.to_string_lossy();
        if name.to_ascii_uppercase().starts_with("GIT_")
            && !command.get_envs().any(|(controlled, value)| {
                value.is_some() && name.eq_ignore_ascii_case(&controlled.to_string_lossy())
            })
        {
            command.env_remove(key);
        }
    }
    let output = command
        .arg("--no-optional-locks")
        .args(args)
        .output()
        .ok()?;
    (output.status.success() && output.stderr.is_empty()).then_some(output.stdout)
}

fn reader_entry_id(listing: &[u8], path: &str, index: bool) -> Option<String> {
    let record = std::str::from_utf8(listing).ok()?.strip_suffix('\0')?;
    if record.contains('\0') {
        return None;
    }
    let (metadata, actual) = record.split_once('\t')?;
    if actual != path {
        return None;
    }
    let words: Vec<_> = metadata.split_ascii_whitespace().collect();
    let oid = match (index, words.as_slice()) {
        (true, ["100644", oid, "0"]) | (false, ["100644", "blob", oid]) => *oid,
        _ => return None,
    };
    cockpit_release_platform_verifier::shared_lower_hex::has_width(oid, &[40, 64])
        .then(|| oid.to_owned())
}

fn reader_blob_digest(repo: &Path, oid: &str) -> Option<String> {
    let size = reader_git_bytes(repo, &["cat-file", "-s", oid])?;
    let size: usize = std::str::from_utf8(&size).ok()?.trim().parse().ok()?;
    if size > MAX_READER_INPUT_BYTES {
        return None;
    }
    let bytes = reader_git_bytes(repo, &["cat-file", "blob", oid])?;
    (bytes.len() == size).then(|| reader_bytes_digest(&bytes))
}

fn reader_worktree_digest(repo: &Path, path: &str) -> Option<String> {
    use std::io::Read;
    let file = repo.join(path);
    if !fs::symlink_metadata(&file).ok()?.is_file() || file.canonicalize().ok()? != file {
        return None;
    }
    let file = fs::File::open(file).ok()?;
    let size = usize::try_from(file.metadata().ok()?.len()).ok()?;
    if size > MAX_READER_INPUT_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    file.take((MAX_READER_INPUT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() == size).then(|| reader_bytes_digest(&bytes))
}

fn reader_comparison(left: Option<&str>, right: Option<&str>) -> &'static str {
    match (left, right) {
        (Some(a), Some(b)) if a == b => "match",
        (Some(_), Some(_)) => "mismatch",
        _ => "unknown",
    }
}

fn reader_checkout_row(repo: &Path, revision: &str, path: &str) -> serde_json::Value {
    use serde_json::json;
    let leaf = path.rsplit_once('/').map_or(path, |(_, leaf)| leaf);
    let reviewed = reader_git_bytes(repo, &["ls-tree", "-z", REVIEWED_READER_TREE, "--", leaf])
        .and_then(|bytes| reader_entry_id(&bytes, leaf, false));
    let head = reader_git_bytes(repo, &["ls-tree", "-z", revision, "--", path])
        .and_then(|bytes| reader_entry_id(&bytes, path, false));
    let index = reader_git_bytes(repo, &["ls-files", "--stage", "-z", "--", path])
        .and_then(|bytes| reader_entry_id(&bytes, path, true));
    let head_bytes = head
        .as_deref()
        .and_then(|oid| reader_blob_digest(repo, oid));
    let index_bytes = if index == head {
        head_bytes.clone()
    } else {
        index
            .as_deref()
            .and_then(|oid| reader_blob_digest(repo, oid))
    };
    let worktree = reader_worktree_digest(repo, path);
    json!({
        "path":path,"reviewedBlob":reviewed,"headBlob":head,"indexBlob":index,
        "headSha256":head_bytes,"indexSha256":index_bytes,"worktreeSha256":worktree,
        "headToReviewed":reader_comparison(head.as_deref(), reviewed.as_deref()),
        "headToIndex":reader_comparison(head_bytes.as_deref(), index_bytes.as_deref()),
        "headToWorktree":reader_comparison(head_bytes.as_deref(), worktree.as_deref()),
        "indexToWorktree":reader_comparison(index_bytes.as_deref(), worktree.as_deref())
    })
}

fn observe_reader_checkout(repo: &Path, revision: &str) -> serde_json::Value {
    use serde_json::json;
    let line = |args: &[&str]| {
        let output = reader_git_bytes(repo, args)?;
        let line = std::str::from_utf8(&output).ok()?.strip_suffix('\n')?;
        Some(line.strip_suffix('\r').unwrap_or(line).to_owned())
    };
    let head_matches = || {
        line(&["rev-parse", "--show-toplevel"]).is_some_and(|top| {
            Path::new(&top).is_absolute()
                && Path::new(&top)
                    .canonicalize()
                    .is_ok_and(|path| path == repo)
        }) && line(&["rev-parse", "--verify", "HEAD"]).as_deref() == Some(revision)
    };
    let rows = head_matches()
        .then(|| READER_REVIEW_PATHS.map(|path| reader_checkout_row(repo, revision, path)))
        .filter(|_| head_matches());
    let state = if rows.is_some() { "sampled" } else { "unknown" };
    let rows = rows.unwrap_or_else(|| {
        READER_REVIEW_PATHS.map(|path| {
            json!({
                "path":path,"headToReviewed":"unknown","headToIndex":"unknown",
                "headToWorktree":"unknown","indexToWorktree":"unknown"
            })
        })
    });
    json!({"candidateSha":revision,"state":state,"files":rows})
}

fn retain_reader_observation(receipt: &mut serde_json::Value, observation: serde_json::Value) {
    const FIELD: &str = "readerCheckoutBytes";
    receipt[FIELD] = observation;
    if !serde_json::to_vec(receipt).is_ok_and(|bytes| bytes.len() < 1024 * 1024) {
        if let Some(object) = receipt.as_object_mut() {
            object.remove(FIELD);
        }
    }
}

pub(super) fn run_diagnostic() -> Result<()> {
    const NATIVE: &str = "x86_64-pc-windows-msvc";
    ensure!(
        cfg!(all(
            target_os = "windows",
            target_arch = "x86_64",
            target_env = "msvc"
        )),
        "Windows diagnostics require the native x64 MSVC host"
    );
    let workspace =
        fs::canonicalize(env::var_os("GITHUB_WORKSPACE").context("missing Windows source root")?)?;
    let context = DiagnosticContext::read(NATIVE)?;
    let repo = workspace;
    let rustc = Command::new("rustc").arg("-vV").output()?;
    ensure!(
        rustc.status.success()
            && String::from_utf8(rustc.stdout)?
                .lines()
                .any(|line| line == "host: x86_64-pc-windows-msvc"),
        "Windows diagnostics require the registered native Rust compiler host"
    );
    ensure_diagnostic_source(&repo, &context.candidate_sha)?;
    let reader_checkout = observe_reader_checkout(&repo, &context.candidate_sha);
    let roles = [
        WindowsRole::Boundaries,
        WindowsRole::RepositoryLifecycle,
        WindowsRole::RepositoryRemaining,
    ];
    let evidence = NativeEvidence::default();
    let expected = CHECKS.iter().flat_map(|check| {
        let parts = if check.role == WindowsRole::RepositoryRemaining {
            2
        } else {
            1
        };
        (0..parts).map(move |part| (check.role.name(), check.name, part))
    });
    let result = run_owned_native_checks(
        &repo,
        &roles,
        &context.candidate_sha,
        None,
        Some(&evidence),
        None,
    )
    .and_then(|()| ensure_diagnostic_source(&repo, &context.candidate_sha))
    .and_then(|()| {
        evidence.verify_complete(
            expected,
            WINDOWS_GIT_PATH_GATE,
            WindowsRole::RepositoryRemaining.name(),
        )
    });
    let scope = roles.map(WindowsRole::name);
    let mut receipt = evidence.render(&context, &scope, result.is_ok());
    retain_reader_observation(&mut receipt, reader_checkout);
    let provider_temp =
        env::var_os("RUNNER_TEMP").context("missing native diagnostic provider temp")?;
    save_win_native_component(Path::new(&provider_temp), &receipt)?;
    println!(
        "Windows native verification component: {}",
        receipt["state"]
    );
    result
}

fn report_native_unit(
    evidence: &NativeEvidence,
    identity: serde_json::Value,
    output: &mut impl std::io::Write,
) {
    let (keys, results): (&[&str], &[&str]) = match identity["kind"].as_str() {
        Some("native_command") => (&["kind", "role", "check", "part"], &["state", "exitCode"]),
        Some("native_gate") => (&["kind", "gateId"], &["state"]),
        Some("native_roster") => (
            &["kind", "role", "check"],
            &["state", "fullCount", "exclusiveCount", "complementCount"],
        ),
        _ => return,
    };
    let snapshot = evidence.phase_rows();
    let mut matches = snapshot.iter().filter(|row| {
        keys.iter()
            .all(|&key| !identity[key].is_null() && row[key] == identity[key])
    });
    let Some(row) = matches.next() else { return };
    if matches.next().is_some() {
        return;
    }
    let mut unit = serde_json::json!({});
    for &key in keys.iter().chain(results) {
        let Some(value) = row.get(key) else { return };
        unit[key] = value.clone();
    }
    let line = format!("Windows native unit result {unit}\n");
    if line.len() <= 1024 {
        let _ = output.write_all(line.as_bytes());
    }
}

fn run_owned_native_checks(
    repo: &Path,
    roles: &[WindowsRole],
    revision: &str,
    initial: Option<&serde_json::Value>,
    evidence: Option<&NativeEvidence>,
    checkpoint: Option<(&DiagnosticContext, &Path)>,
) -> Result<()> {
    let scratch = tempfile::Builder::new()
        .prefix("w")
        .tempdir_in(env::var_os("RUNNER_TEMP").context("missing scratch directory")?)?;
    let runner = env::current_exe()?.with_file_name("cockpit-ci-build-warning-runner.exe");
    ensure!(
        fs::symlink_metadata(&runner)?.is_file(),
        "missing pinned Windows warning runner"
    );
    let cpu = thread::available_parallelism().map_or(1, NonZeroUsize::get);
    let memory = available_memory_mib();
    let slots = native_slots(cpu, memory);
    if checkpoint.is_some() {
        println!("Windows diagnostic admission: cpu={cpu} free_mib={memory:?} slots={slots}");
        ensure!(
            roles.len() < 2 || slots.get() == 2,
            "Windows repository pair requires two measured native slots"
        );
    }
    let cargo_jobs = OsString::from((cpu / slots).max(1).to_string());
    let git_gate = run_git_path_gate(
        repo,
        scratch.path(),
        &runner,
        &cargo_jobs,
        revision,
        initial,
    );
    if let Some(evidence) = evidence {
        evidence.git_path_gate(&git_gate);
        report_native_unit(
            evidence,
            serde_json::json!({"kind":"native_gate","gateId":WINDOWS_GIT_PATH_GATE}),
            &mut std::io::stderr(),
        );
    }
    git_gate?;
    let diagnostics = if evidence.is_some() {
        scratch.path().join("failure-diagnostics")
    } else {
        repo.join("target/ci-failure-diagnostics")
    };
    let run_role = |shard, role: WindowsRole| -> Result<()> {
        let shard_root = scratch.path().join(format!("shard-{shard}"));
        let role_temp = scratch.path().join(role.scratch_component());
        fs::create_dir_all(&role_temp)?;
        for check in CHECKS.iter().filter(|check| check.role == role) {
            ensure!(
                has_locked_cargo_options(check.arguments),
                "Windows native check lost its exact Cargo dependency lock: {}",
                check.name
            );
            let configure = |command: &mut Command| {
                if evidence.is_some() {
                    without_workflow_credentials(command);
                }
                command
                    .current_dir(repo)
                    .env("CARGO_TARGET_DIR", shard_root.join("cargo-target"))
                    .env("CARGO_BUILD_JOBS", &cargo_jobs)
                    .env("TMP", &role_temp)
                    .env("TEMP", &role_temp)
                    .env("TMPDIR", &role_temp)
                    .env("CI_FAILURE_DIAGNOSTIC_DIR", &diagnostics)
                    .env(
                        "CI_FAILURE_DIAGNOSTIC_SCOPE",
                        format!("windows-{}", role.name()),
                    )
                    .env_remove("GIT_CONFIG_GLOBAL")
                    .env_remove("GIT_CONFIG_NOSYSTEM");
                if check.isolate_git {
                    command.envs(test_git_environment::isolated_git_config());
                }
            };
            let make_checked_command = |arguments: &[&str]| {
                let mut command = Command::new(&runner);
                command.arg("check-command");
                if check.require_test_result {
                    command.arg("--require-test-result");
                }
                command.args(["--", "cargo"]).args(arguments);
                configure(&mut command);
                command
            };
            let baseline: Vec<_> = check.arguments.split_ascii_whitespace().collect();
            let mut arguments = vec![baseline.clone()];
            if role == WindowsRole::RepositoryRemaining {
                let platform_filters = baseline
                    .iter()
                    .position(|arg| *arg == "--")
                    .context("Windows repository library baseline has no test arguments")?;
                let mut exclusive = baseline[..=platform_filters].to_vec();
                exclusive.extend(["--exact", "--test-threads=1", EXCLUSIVE_REPOSITORY_TEST]);
                let mut complement = baseline.clone();
                complement.extend(["--skip", EXCLUSIVE_REPOSITORY_TEST]);
                let list = |label: &str, arguments: &[&str]| -> Result<String> {
                    let mut command = Command::new("cargo");
                    configure(&mut command);
                    let output = command
                        .args(arguments)
                        .args(["--list", "--format", "terse"])
                        .output()
                        .with_context(|| {
                            format!("could not start Windows library roster {label}")
                        })?;
                    ensure!(
                        output.status.success(),
                        "Windows repository library roster {label} failed ({})",
                        output.status
                    );
                    ensure!(
                        output.stdout.len() <= MAX_REPOSITORY_TEST_ROSTER_BYTES,
                        "Windows repository library roster exceeded its output bound"
                    );
                    String::from_utf8(output.stdout)
                        .context("Windows repository library roster is not UTF-8")
                };
                let baseline_roster = list("test-roster-baseline", &baseline)?;
                let count = verify_exclusive_repository_roster(
                    EXCLUSIVE_REPOSITORY_TEST,
                    &baseline_roster,
                    &list("test-roster-exclusive", &exclusive)?,
                    &list("test-roster-complement", &complement)?,
                )
                .map_err(anyhow::Error::msg)?;
                println!(
                    "Windows repository library roster: {count} = 1 + {}",
                    count - 1
                );
                if let Some(evidence) = evidence {
                    evidence.roster(role.name(), check.name, &baseline_roster, count);
                    report_native_unit(
                        evidence,
                        serde_json::json!({"kind":"native_roster","role":role.name(),"check":check.name}),
                        &mut std::io::stderr(),
                    );
                }
                arguments = vec![exclusive, complement];
            }
            for (part, arguments) in arguments.into_iter().enumerate() {
                let mut command = make_checked_command(&arguments);
                println!("Windows {}: {}", role.name(), check.name);
                let result = command.status();
                if let Some(evidence) = evidence {
                    evidence.command(role.name(), check.name, part, &result);
                    report_native_unit(
                        evidence,
                        serde_json::json!({"kind":"native_command","role":role.name(),"check":check.name,"part":part}),
                        &mut std::io::stderr(),
                    );
                }
                let result = result.with_context(|| format!("could not start {}", check.name))?;
                ensure!(
                    result.success(),
                    "Windows {}: {} failed ({result})",
                    role.name(),
                    check.name
                );
            }
        }
        Ok(())
    };
    let observations = execute(roles, slots, |shard, role| {
        let started = std::time::Instant::now();
        if checkpoint.is_some() {
            println!("Windows diagnostic role {}: IN", role.name());
        }
        let result = run_role(shard, role);
        if let Some((context, temp)) = checkpoint {
            println!(
                "Windows diagnostic role {}: OUT elapsed_ms={} passed={}",
                role.name(),
                started.elapsed().as_millis(),
                result.is_ok()
            );
            if let Some((name, evidence)) = match role {
                WindowsRole::Boundaries => None,
                WindowsRole::RepositoryLifecycle => evidence.map(|e| ("repository-lifecycle", e)),
                WindowsRole::RepositoryRemaining => evidence.map(|e| ("repository-remaining", e)),
            } {
                let rows = evidence
                    .phase_rows()
                    .into_iter()
                    .filter(|row| row["role"] == role.name())
                    .collect();
                let snapshot =
                    NativeEvidence::from_rows(rows).render(context, &[role.name()], result.is_ok());
                save_windows_phase(temp, name, &snapshot)?;
            }
        }
        result
    })
    .map_err(|reason| anyhow::anyhow!("Windows shard scheduling failed: {reason:?}"))?;
    let mut failures = Vec::new();
    for (role, result) in observations {
        if let Err(reason) = result {
            failures.push(format!("{}: {reason:#}", role.name()));
        }
    }
    ensure!(
        failures.is_empty(),
        "Windows native suites failed:\n{}",
        failures.join("\n")
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_git_path_gate_requires_exact_controller_and_candidate_registry_row() {
        let manifest = WINDOWS_GIT_PATH_MANIFEST;
        let command = registered_git_path_command(manifest, manifest).unwrap();
        assert_eq!(&command[..2], ["cargo", "test"]);
        assert!(command.iter().any(|value| value == "--exact"));
        let mut modified: serde_json::Value = serde_json::from_slice(manifest).unwrap();
        let rows = modified["gates"].as_array_mut().unwrap();
        let index = rows
            .iter()
            .position(|row| row["id"] == WINDOWS_GIT_PATH_GATE)
            .unwrap();
        let original = rows[index].clone();
        rows[index]["command"] = serde_json::json!(["cargo", "metadata"]);
        let wrong = serde_json::to_vec(&modified).unwrap();
        assert!(registered_git_path_command(manifest, &wrong).is_err());
        assert!(registered_git_path_command(&wrong, &wrong).is_err());

        let rows = modified["gates"].as_array_mut().unwrap();
        rows[index] = original.clone();
        rows.insert(index, original);
        let duplicate = serde_json::to_vec(&modified).unwrap();
        assert!(registered_git_path_command(manifest, &duplicate).is_err());
        assert!(registered_git_path_command(manifest, br#"{"gates":[]}"#).is_err());
    }

    #[test]
    fn gate_prepares_only_the_locked_root_windows_dependencies() {
        let repo = Path::new("fixture-source");
        let temp = Path::new("fixture-temp");
        let fetch = windows_root_fetch_command(repo, temp);
        assert_eq!(fetch.get_program(), "cargo");
        assert_eq!(fetch.get_current_dir(), Some(temp));
        assert_eq!(
            fetch.get_args().collect::<Vec<_>>(),
            [
                OsString::from("fetch"),
                OsString::from("--locked"),
                OsString::from("--manifest-path"),
                repo.join("Cargo.toml").into_os_string(),
                OsString::from("--target"),
                OsString::from("x86_64-pc-windows-msvc"),
            ]
        );
    }

    #[test]
    fn native_diagnostic_checkout_rejects_untracked_input_and_persisted_git_headers() {
        let scratch = tempfile::tempdir().unwrap();
        let repo = scratch.path();
        let git = |args: &[&str]| {
            assert!(
                Command::new("git")
                    .current_dir(repo)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        };
        git(&["init", "-q"]);
        assert!(ensure_plain_diagnostic_checkout(repo).is_ok());
        let extra = repo.join("extra-source-file");
        fs::write(&extra, b"untracked input").unwrap();
        assert!(ensure_plain_diagnostic_checkout(repo).is_err());
        fs::remove_file(extra).unwrap();
        git(&[
            "config",
            "--local",
            "http.https://example.invalid/.extraheader",
            "mock",
        ]);
        assert!(ensure_plain_diagnostic_checkout(repo).is_err());
        git(&[
            "config",
            "--local",
            "--unset",
            "http.https://example.invalid/.extraheader",
        ]);
        assert!(ensure_plain_diagnostic_checkout(repo).is_ok());
    }

    #[test]
    fn committed_manifest_uses_exact_unreplaced_tree_and_not_the_worktree() {
        let directory = tempfile::tempdir().unwrap();
        let repo = directory.path();
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .current_dir(repo)
                .env(
                    "GIT_CONFIG_GLOBAL",
                    if cfg!(windows) { "NUL" } else { "/dev/null" },
                )
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout).unwrap()
        };
        git(&["init", "-q"]);
        let path = repo.join(WINDOWS_GIT_PATH_MANIFEST_PATH);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let commit = |contents: &[u8]| {
            fs::write(&path, contents).unwrap();
            git(&["add", "--", WINDOWS_GIT_PATH_MANIFEST_PATH]);
            git(&[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-q",
                "--no-gpg-sign",
                "-m",
                "fixture evidence",
            ]);
            git(&["rev-parse", "HEAD"]).trim().to_owned()
        };
        let original = commit(b"original\n");
        let other = commit(b"other\n");
        git(&["replace", &original, &other]);
        fs::write(&path, b"working copy\n").unwrap();

        assert_eq!(
            committed_git_path_manifest(repo, &original).unwrap(),
            b"original\n"
        );
        assert!(committed_git_path_manifest(repo, "HEAD").is_err());
    }

    #[test]
    fn role_scratch_components_remain_short_and_disjoint() {
        let roles = [
            WindowsRole::Boundaries,
            WindowsRole::RepositoryLifecycle,
            WindowsRole::RepositoryRemaining,
        ];
        let components = roles.map(WindowsRole::scratch_component);
        assert!(components.iter().all(|name| name.len() == 1));
        assert_eq!(
            components
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            roles.len()
        );
    }

    #[test]
    fn unit_report_selects_the_recorded_part_across_shards() {
        use serde_json::json;
        let key = json!({"kind":"native_command","role":"repository-library-remaining","check":"suite","part":1});
        let mut row = key.clone();
        row["state"] = json!("failed");
        row["exitCode"] = json!(101);
        let mut other = row.clone();
        other["part"] = json!(0);
        other["state"] = json!("passed");
        other["exitCode"] = json!(0);
        let rows = vec![
            row.clone(),
            other.clone(),
            json!({"kind":"native_command","role":"boundaries","check":"suite","part":1,"state":"not_started","exitCode":null}),
        ];
        let evidence = NativeEvidence::from_rows(rows.clone());
        let mut out = Vec::new();
        report_native_unit(&evidence, key.clone(), &mut out);
        let line = std::str::from_utf8(&out)
            .unwrap()
            .strip_prefix("Windows native unit result ")
            .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(line).unwrap(),
            row
        );
        assert_eq!(evidence.phase_rows(), rows);
        let single = NativeEvidence::from_rows(vec![row.clone()]);
        let mut partial = key.clone();
        partial.as_object_mut().unwrap().remove("part");
        let mut missing = Vec::new();
        report_native_unit(&single, partial, &mut missing);
        assert!(missing.is_empty());
        for records in [vec![other], vec![row.clone(), row]] {
            let mut out = Vec::new();
            report_native_unit(&NativeEvidence::from_rows(records), key.clone(), &mut out);
            assert!(out.is_empty());
        }
    }

    #[test]
    fn unit_report_is_bounded_redacted_and_best_effort() {
        use serde_json::json;
        struct Writer(Vec<u8>, usize);
        impl std::io::Write for Writer {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                if self.1 == 0 {
                    return Err(std::io::ErrorKind::BrokenPipe.into());
                }
                let n = bytes.len().min(self.1);
                self.0.extend_from_slice(&bytes[..n]);
                Ok(n)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let evidence = NativeEvidence::default();
        evidence.roster("role", "suite", "private\nmaterial", 2);
        evidence.git_path_gate(&Ok(()));
        evidence.command(
            "role",
            "suite",
            0,
            &Err(std::io::ErrorKind::NotFound.into()),
        );
        let original = evidence.phase_rows();
        for key in [
            json!({"kind":"native_roster","role":"role","check":"suite"}),
            json!({"kind":"native_gate","gateId":WINDOWS_GIT_PATH_GATE}),
            json!({"kind":"native_command","role":"role","check":"suite","part":0}),
        ] {
            let mut writer = Writer(Vec::new(), 3);
            report_native_unit(&evidence, key.clone(), &mut writer);
            let text = String::from_utf8(writer.0).unwrap();
            assert!(text.ends_with('\n') && text.len() <= 1024);
            let unit: serde_json::Value =
                serde_json::from_str(text.strip_prefix("Windows native unit result ").unwrap())
                    .unwrap();
            let mut expected = original
                .iter()
                .find(|row| row["kind"] == key["kind"])
                .unwrap()
                .clone();
            expected.as_object_mut().unwrap().remove("libtestRecords");
            assert_eq!(unit, expected);
            report_native_unit(&evidence, key, &mut Writer(Vec::new(), 0));
        }
        assert_eq!(evidence.phase_rows(), original);
    }

    #[test]
    fn slots_require_measured_memory_and_cpu_headroom() {
        assert_eq!(native_slots(8, None).get(), 1);
        assert_eq!(native_slots(8, Some(8191)).get(), 1);
        assert_eq!(native_slots(2, Some(16384)).get(), 1);
        assert_eq!(native_slots(8, Some(8192)).get(), 2);
    }
}

#[test]
fn windows_reader_checkout_reports_raw_bytes_without_exposing_content() {
    let temporary = tempfile::tempdir().unwrap();
    let repo = temporary.path().canonicalize().unwrap();
    let git = |args: &[&str]| reader_git_bytes(&repo, args).unwrap();
    git(&["init", "-q"]);
    let path = READER_REVIEW_PATHS[0];
    let file = repo.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, b"PRIVATE_FIXTURE\n").unwrap();
    let stage_raw = || {
        let object = git(&["hash-object", "--no-filters", "-w", "--", path]);
        let object = std::str::from_utf8(&object).unwrap().trim();
        git(&[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("100644,{object},{path}"),
        ]);
    };
    stage_raw();
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "reader fixture",
        "--no-gpg-sign",
    ]);
    let head = String::from_utf8(git(&["rev-parse", "HEAD"])).unwrap();
    let sample = || observe_reader_checkout(&repo, head.trim());
    let first = sample();
    assert_eq!(first["files"][0]["headToIndex"], "match");
    assert_eq!(first["files"][0]["headToWorktree"], "match");
    assert_eq!(first["files"][0]["headToReviewed"], "unknown");
    assert_eq!(first["files"][1]["headToIndex"], "unknown");
    assert!(!first.to_string().contains("PRIVATE_FIXTURE"));
    fs::write(&file, b"PRIVATE_FIXTURE\r\n").unwrap();
    let dirty = sample();
    assert_eq!(dirty["files"][0]["headToIndex"], "match");
    assert_eq!(dirty["files"][0]["headToWorktree"], "mismatch");
    stage_raw();
    let staged = sample();
    assert_eq!(staged["files"][0]["headToIndex"], "mismatch");
    assert_eq!(staged["files"][0]["indexToWorktree"], "match");
    assert_eq!(
        observe_reader_checkout(file.parent().unwrap(), head.trim())["state"],
        "unknown"
    );
    assert_eq!(
        observe_reader_checkout(&repo, &"0".repeat(40))["files"][0]["headToIndex"],
        "unknown"
    );
}

#[test]
fn windows_reader_checkout_observation_keeps_existing_receipt_size_bound() {
    use serde_json::json;
    let mut receipt = json!({"prior": "x".repeat(1024 * 1024 - 13)});
    let before = receipt.clone();
    assert!(serde_json::to_vec(&before).unwrap().len() < 1024 * 1024);
    retain_reader_observation(&mut receipt, json!({"files":[]}));
    assert_eq!(receipt, before);
    let mut receipt = json!({"state":"passed"});
    retain_reader_observation(&mut receipt, json!({"files":[]}));
    assert_eq!(receipt["readerCheckoutBytes"]["files"], json!([]));
}
