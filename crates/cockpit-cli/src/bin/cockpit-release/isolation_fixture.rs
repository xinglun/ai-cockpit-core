use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Output},
};

use serde_json::{Value, json};

const MISSING_SCANNER: &str =
    "AI_COCKPIT_ISOLATION_BIN must point to the Rust scanner for this regression test";

#[cfg(unix)]
fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
}

fn temporary_fixture() -> io::Result<tempfile::TempDir> {
    let parent = env::var_os("TMPDIR")
        .filter(|path| !path.is_empty())
        .map_or_else(|| PathBuf::from("/tmp"), PathBuf::from);
    tempfile::Builder::new()
        .prefix("ai-cockpit-isolation-manifest-regression.")
        .rand_bytes(6)
        .tempdir_in(fs::canonicalize(parent)?)
}

#[derive(Clone, Copy)]
enum Helper {
    Identity,
    Record,
    Containment,
    AdopterContainment,
}

impl Helper {
    fn name(self) -> &'static str {
        match self {
            Self::Identity => "path_identity",
            Self::Record => "manifest_record",
            Self::Containment => "validate_manifest_symlink_containment",
            Self::AdopterContainment => "check_adopter_manifest_containment",
        }
    }
}

struct FixtureRunner<'a> {
    scanner: &'a Path,
    helper: Option<&'a Path>,
}

impl FixtureRunner<'_> {
    fn call(&self, helper: Helper, args: &[&Path]) -> io::Result<Output> {
        self.call_using_scanner(helper, args, self.scanner)
    }

    fn call_using_scanner(
        &self,
        helper: Helper,
        args: &[&Path],
        scanner: &Path,
    ) -> io::Result<Output> {
        let script = self
            .helper
            .ok_or_else(|| io::Error::other("legacy comparison is not enabled"))?;
        Command::new("bash")
            .args([
                "-c",
                "set -euo pipefail; source \"$1\"; shift; \"$@\"",
                "isolation-fixture",
            ])
            .arg(script)
            .arg(helper.name())
            .args(args)
            .env("AI_COCKPIT_ISOLATION_BIN", scanner)
            .output()
    }

    fn require(&self, helper: Helper, args: &[&Path]) -> io::Result<Vec<u8>> {
        success(helper.name(), self.call(helper, args)?)
    }
}

#[derive(Debug)]
struct ChildFailure {
    operation: String,
    status: std::process::ExitStatus,
}

impl std::fmt::Display for ChildFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} failed ({})", self.operation, self.status)
    }
}

impl std::error::Error for ChildFailure {}

impl ChildFailure {
    fn exit_code(&self) -> ExitCode {
        use std::os::unix::process::ExitStatusExt;
        let code = self
            .status
            .code()
            .or_else(|| self.status.signal().map(|signal| 128 + signal));
        ExitCode::from(code.and_then(|value| u8::try_from(value).ok()).unwrap_or(1))
    }
}

fn success(operation: &str, output: Output) -> io::Result<Vec<u8>> {
    io::stderr().write_all(&output.stderr)?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(io::Error::other(ChildFailure {
            operation: operation.to_owned(),
            status: output.status,
        }))
    }
}

fn require(condition: bool, diagnostic: &str) -> io::Result<()> {
    if condition {
        Ok(())
    } else {
        Err(io::Error::other(diagnostic))
    }
}

fn records(path: &Path) -> io::Result<Vec<Value>> {
    fs::read_to_string(path)?
        .lines()
        .map(|line| serde_json::from_str(line).map_err(io::Error::other))
        .collect()
}

fn entry<'a>(entries: &'a [Value], relative: &str, kind: &str) -> io::Result<&'a Value> {
    entries
        .iter()
        .find(|value| value["path"] == relative && value["type"] == kind)
        .ok_or_else(|| io::Error::other(format!("manifest lacks {kind} record: {relative}")))
}

fn link_entry(entries: &[Value], target: &str, resolved: &Path) -> io::Result<()> {
    let record = entry(entries, "file-link", "symlink")?;
    require(
        record["target"] == target
            && record["resolvedTarget"] == resolved.to_string_lossy().as_ref(),
        "symlink literal or resolved manifest target differs",
    )
}

fn digest_entry(root: &Path, entries: &[Value]) -> io::Result<()> {
    let digest = cockpit_release::manifest::sha256_file(&root.join("nested/file.txt"))
        .map_err(io::Error::other)?;
    require(
        entry(entries, "nested/file.txt", "file")?["digest"] == format!("sha256:{digest}"),
        "manifest file digest differs",
    )
}

fn tree_manifest(scanner: &Path, root: &Path, output: &Path) -> io::Result<()> {
    success(
        "manifest_tree",
        Command::new(scanner)
            .args(["isolation-manifest", "--root"])
            .arg(root)
            .arg("--output")
            .arg(output)
            .output()?,
    )
    .map(|_| ())
}

fn without_trailing_lines(bytes: &[u8]) -> &[u8] {
    let length = bytes
        .iter()
        .rposition(|byte| *byte != b'\n')
        .map_or(0, |last| last + 1);
    &bytes[..length]
}

fn compare_missing(runner: &FixtureRunner<'_>, root: &Path, scratch: &Path) -> io::Result<()> {
    let relative = "selected-but-removed.txt";
    let expected = json!({
        "path": relative, "type": "missing", "mode": "0", "size": "0", "mtime": "0",
        "digest": null, "target": null, "resolvedTarget": null,
    });
    let paths = scratch.join("missing.paths");
    let manifest = scratch.join("missing.manifest");
    fs::write(&paths, b"nested/file.txt\0selected-but-removed.txt\0")?;
    success(
        "selected-path Rust manifest",
        Command::new(runner.scanner)
            .args(["isolation-manifest", "--root"])
            .arg(root)
            .arg("--paths-file")
            .arg(paths)
            .arg("--output")
            .arg(&manifest)
            .output()?,
    )?;
    let report = fs::read_to_string(&manifest)?;
    let mut missing_line = None;
    for line in report.lines() {
        let record: Value = serde_json::from_str(line).map_err(io::Error::other)?;
        if record["path"] == relative {
            require(
                missing_line.is_none(),
                "duplicate selected-path missing record",
            )?;
            require(
                record == expected,
                "Rust missing record is not the expected schema",
            )?;
            missing_line = Some(line);
        }
    }
    let rust = missing_line
        .ok_or_else(|| io::Error::other(format!("manifest lacks missing record: {relative}")))?;
    if runner.helper.is_none() {
        return Ok(());
    }
    let shell = runner.require(Helper::Record, &[&root.join(relative), Path::new(relative)])?;
    let record: Value = serde_json::from_slice(&shell).map_err(io::Error::other)?;
    require(
        record == expected,
        "shell missing record is not the expected schema",
    )?;
    require(
        rust.as_bytes() == without_trailing_lines(&shell),
        &format!(
            "Rust selected-path missing record differs from Shell helper\nShell: {}\nRust: {rust}",
            String::from_utf8_lossy(without_trailing_lines(&shell)),
        ),
    )
}

fn path_identity(runner: &FixtureRunner<'_>, path: &Path) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let metadata = fs::metadata(path)?;
    let identity = (metadata.dev(), metadata.ino());
    if runner.helper.is_some() {
        let legacy = runner.require(Helper::Identity, &[path])?;
        require(
            without_trailing_lines(&legacy) == format!("{}\t{}", identity.0, identity.1).as_bytes(),
            "Rust path identity differs from Shell helper",
        )?;
    }
    Ok(identity)
}

fn containment_passes(
    runner: &FixtureRunner<'_>,
    root: &Path,
    manifest: &Path,
) -> io::Result<bool> {
    if runner.helper.is_some() {
        let legacy = runner.call(Helper::Containment, &[root, manifest])?;
        let adopter = runner.call(Helper::AdopterContainment, &[root, manifest])?;
        require(
            adopter.status.code() == legacy.status.code(),
            "adopter containment exit code differs from the Shell oracle",
        )?;
        io::stderr().write_all(&adopter.stderr)?;
        return Ok(adopter.status.success());
    }
    let result = Command::new(runner.scanner)
        .args(["isolation-manifest", "--root"])
        .arg(root)
        .arg("--check-containment-of")
        .arg(manifest)
        .output()?;
    if result.status.success() {
        return Ok(true);
    }
    let diagnostic = String::from_utf8_lossy(&result.stderr);
    if result.status.code() == Some(1)
        && (diagnostic.contains("symlink target is unresolved:")
            || diagnostic.contains("symlink target escapes allowed root:"))
    {
        io::stderr().write_all(&result.stderr)?;
        return Ok(false);
    }
    success("check Rust manifest containment", result).map(|_| false)
}

#[cfg(unix)]
fn tree_fixture(runner: &FixtureRunner<'_>, scratch: &Path) -> io::Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let root = scratch.join("tree");
    let before = scratch.join("tree-before");
    let after = scratch.join("tree-after");
    fs::create_dir_all(root.join("empty-directory"))?;
    fs::create_dir(root.join("nested"))?;
    fs::write(root.join("nested/file.txt"), b"alpha\n")?;
    symlink("nested/file.txt", root.join("file-link"))?;
    tree_manifest(runner.scanner, &root, &before)?;
    let identity = path_identity(runner, &root)?;
    fs::write(root.join("nested/identity.txt"), b"identity-stability\n")?;
    require(
        path_identity(runner, &root)? == identity,
        "path identity changed after contents were written below the root",
    )?;
    let initial = records(&before)?;
    entry(&initial, "empty-directory", "directory")?;
    link_entry(&initial, "nested/file.txt", &root.join("nested/file.txt"))?;
    digest_entry(&root, &initial)?;
    require(
        containment_passes(runner, &root, &before)?,
        "manifest rejected the in-root symlink target",
    )?;
    compare_missing(runner, &root, scratch)?;

    fs::write(root.join("nested/file.txt"), b"beta\n")?;
    fs::set_permissions(
        root.join("empty-directory"),
        fs::Permissions::from_mode(0o700),
    )?;
    fs::remove_file(root.join("file-link"))?;
    symlink("nested", root.join("file-link"))?;
    fs::create_dir(root.join("new-directory"))?;
    tree_manifest(runner.scanner, &root, &after)?;
    require(
        fs::read(&before)? != fs::read(&after)?,
        "manifest did not detect content, metadata, directory, and symlink mutations",
    )?;
    let mutated = records(&after)?;
    digest_entry(&root, &mutated)?;
    link_entry(&mutated, "nested", &root.join("nested"))?;
    entry(&mutated, "new-directory", "directory")?;

    symlink("missing-target", root.join("dangling-link"))?;
    tree_manifest(runner.scanner, &root, &after)?;
    require(
        !containment_passes(runner, &root, &after)?,
        "manifest accepted an unresolved symlink target",
    )?;
    fs::remove_file(root.join("dangling-link"))?;

    let outside = scratch.join("outside");
    fs::create_dir(&outside)?;
    symlink(&outside, root.join("outside-link"))?;
    tree_manifest(runner.scanner, &root, &after)?;
    require(
        !containment_passes(runner, &root, &after)?,
        "manifest accepted a symlink target outside its allowed root",
    )?;

    if runner.helper.is_some() {
        let malformed = scratch.join("malformed.manifest");
        fs::write(&malformed, b"not JSON\n")?;
        let rejected = runner.call(Helper::AdopterContainment, &[&root, &malformed])?;
        require(
            rejected.status.code() == Some(1)
                && !rejected.stderr.is_empty()
                && rejected.stdout.is_empty(),
            "adopter containment must propagate the native parse failure",
        )?;

        let old_scanner = scratch.join("old-scanner");
        fs::write(
            &old_scanner,
            b"#!/bin/sh\n[ \"$*\" = 'isolation-manifest --help' ] || exit 99\nprintf '%s\\n' 'Usage: isolation-manifest --root ROOT'\n",
        )?;
        fs::set_permissions(&old_scanner, fs::Permissions::from_mode(0o700))?;
        for (manifest, expected_code) in [(&before, 0), (&after, 1)] {
            let fallback = runner.call_using_scanner(
                Helper::AdopterContainment,
                &[&root, manifest],
                &old_scanner,
            )?;
            require(
                fallback.status.code() == Some(expected_code),
                "adopter containment did not retain the old scanner fallback",
            )?;
        }
        let legacy_manifest = scratch.join("legacy-reader.manifest");
        let legacy_rejected = scratch.join("legacy-rejected-reader.manifest");
        for (path, manifest) in [
            ("file-link", &legacy_manifest),
            ("outside-link", &legacy_rejected),
        ] {
            let line = runner.require(Helper::Record, &[&root.join(path), Path::new(path)])?;
            fs::write(manifest, line)?;
        }
        for (manifest, expected_code) in [
            (&legacy_manifest, 0),
            (&legacy_rejected, 1),
            (&malformed, 1),
        ] {
            let independent_reader = runner.call_using_scanner(
                Helper::AdopterContainment,
                &[&root, manifest, runner.scanner],
                &old_scanner,
            )?;
            require(
                independent_reader.status.code() == Some(expected_code)
                    && (expected_code == 0 || !independent_reader.stderr.is_empty()),
                "current adopter reader changed the result for the isolated manifest",
            )?;
        }
    }
    Ok(())
}

fn git(root: &Path, args: &[&str]) -> io::Result<()> {
    success(
        "fixture Git command",
        Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()?,
    )
    .map(|_| ())
}

fn source_manifest(
    scanner: &Path,
    root: &Path,
    excluded: &Path,
    output: &Path,
) -> io::Result<Output> {
    Command::new(scanner)
        .args(["isolation-manifest", "--root"])
        .arg(root)
        .arg("--source-checkout-output")
        .arg(excluded)
        .arg("--output")
        .arg(output)
        .output()
}

fn source_fixture(scanner: &Path, scratch: &Path) -> io::Result<()> {
    let source = scratch.join("source");
    let output = source.join(".ai/declared-output");
    let before = scratch.join("source-before");
    let output_only = scratch.join("source-output-only");
    let loose = scratch.join("source-loose");
    let after = scratch.join("source-after");
    fs::create_dir_all(source.join(".ai/untracked"))?;
    git(&source, &["init", "-q"])?;
    git(&source, &["config", "user.name", "Isolation Test"])?;
    git(
        &source,
        &["config", "user.email", "isolation@example.invalid"],
    )?;
    fs::write(source.join("tracked.txt"), b"tracked\n")?;
    git(&source, &["add", "tracked.txt"])?;
    git(&source, &["commit", "-qm", "initial"])?;
    fs::write(source.join(".ai/untracked/state.json"), b"before\n")?;
    fs::write(source.join("loose.txt"), b"loose-before\n")?;
    success(
        "source checkout manifest",
        source_manifest(scanner, &source, &output, &before)?,
    )?;
    fs::create_dir_all(&output)?;
    fs::write(output.join("receipt.json"), b"ignored-before\n")?;
    success(
        "source checkout manifest",
        source_manifest(scanner, &source, &output, &output_only)?,
    )?;
    require(
        fs::read(&before)? == fs::read(&output_only)?,
        "declared output creation changed the source manifest through ancestor metadata",
    )?;
    fs::write(source.join("loose.txt"), b"loose-after\n")?;
    success(
        "source checkout manifest",
        source_manifest(scanner, &source, &output, &loose)?,
    )?;
    require(
        fs::read(&output_only)? != fs::read(&loose)?,
        "source manifest did not detect a mutation to an untracked non-.ai file",
    )?;
    entry(&records(&loose)?, "loose.txt", "file")?;

    fs::write(source.join("loose.txt"), b"loose-before\n")?;
    fs::write(source.join(".ai/untracked/state.json"), b"after\n")?;
    fs::write(output.join("receipt.json"), b"ignored-after\n")?;
    success(
        "source checkout manifest",
        source_manifest(scanner, &source, &output, &after)?,
    )?;
    require(
        fs::read(&before)? != fs::read(&after)?,
        "source manifest did not detect a mutation below an existing untracked .ai directory",
    )?;
    let entries = records(&after)?;
    entry(&entries, ".ai/untracked/state.json", "file")?;
    require(
        !entries.iter().any(|record| {
            record["path"]
                .as_str()
                .is_some_and(|path| path.starts_with(".ai/declared-output"))
        }),
        "source manifest included the declared output directory",
    )?;

    let plain_directory = scratch.join("not-a-checkout");
    fs::create_dir(&plain_directory)?;
    let rejected_manifest = scratch.join("rejected-source");
    let rejected = source_manifest(scanner, &plain_directory, &output, &rejected_manifest)?;
    require(
        !rejected.status.success()
            && String::from_utf8_lossy(&rejected.stderr).contains("list Git source paths:"),
        "non-Git source directory did not produce the expected scan failure",
    )
}

fn fallback_fixture(scanner: &Path, scratch: &Path) -> io::Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let old = scratch.join("isolated-old-capability-probe");
    let strict = scratch.join("isolated-strict-capability-probe");
    for (path, help, action) in [
        (
            &old,
            "Usage: isolation-manifest --root ROOT",
            r#"exec "$AI_COCKPIT_ISOLATION_BIN" "$@""#,
        ),
        (
            &strict,
            "Usage: isolation-manifest --check-containment-of FILE",
            "exit 73",
        ),
    ] {
        fs::write(
            path,
            format!(
                "#!/bin/sh\nif [ \"$*\" = 'isolation-manifest --help' ]; then printf '%s\\n' '{help}'; exit 0; fi\n{action}\n"
            ),
        )?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    let source = scratch.join("fallback-source");
    fs::create_dir(&source)?;
    git(&source, &["init", "-q"])?;
    fs::write(source.join("known.txt"), b"source data\n")?;
    git(&source, &["add", "known.txt"])?;
    fs::create_dir(source.join(".ai"))?;
    fs::write(source.join(".ai/state.json"), b"{}\n")?;
    let omitted = source.join(".ai/omitted");
    fs::create_dir(&omitted)?;
    fs::write(omitted.join("receipt.json"), b"local fixture output\n")?;
    symlink("known.txt", source.join("contained"))?;
    let native = scratch.join("native-source-manifest");
    let fallback = scratch.join("fallback-source-manifest");
    success(
        "preferred source scanner",
        source_manifest(scanner, &source, &omitted, &native)?,
    )?;

    let helper = env::current_exe()?;
    let command = |reader: &Path| {
        let mut command = Command::new(&helper);
        command.env("AI_COCKPIT_ISOLATION_BIN", scanner);
        command
            .arg("isolation-manifest")
            .arg("--root")
            .arg(&source)
            .arg("--scanner")
            .arg(reader);
        command
    };
    success(
        "Rust adopter source fallback",
        command(&old)
            .arg("--source-checkout-output")
            .arg(&omitted)
            .arg("--output")
            .arg(&fallback)
            .output()?,
    )?;
    require(
        fs::read(&native)? == fs::read(&fallback)?,
        "old scanner fallback changed source report bytes",
    )?;

    success(
        "Rust adopter containment fallback",
        command(&old)
            .arg("--check-containment-of")
            .arg(&fallback)
            .output()?,
    )?;
    let strict_rejection = command(&strict)
        .arg("--check-containment-of")
        .arg(&fallback)
        .output()?;
    require(
        strict_rejection.status.code() == Some(73),
        "native containment rejection was retried",
    )?;
    let malformed = scratch.join("fallback-malformed-manifest");
    fs::write(&malformed, b"not JSON\n")?;
    let rejection = command(&old)
        .arg("--check-containment-of")
        .arg(malformed)
        .output()?;
    require(
        rejection.status.code() == Some(1) && !rejection.stderr.is_empty(),
        "old scanner fallback accepted malformed evidence",
    )?;
    Ok(())
}

#[cfg(unix)]
pub(crate) fn run(repo: &Path, legacy_comparison: bool) -> io::Result<ExitCode> {
    let repo = fs::canonicalize(repo)?;
    let helper = if legacy_comparison {
        let path = env::var_os("AI_COCKPIT_ISOLATION_LEGACY_HELPER")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| {
                io::Error::other("legacy comparison requires AI_COCKPIT_ISOLATION_LEGACY_HELPER")
            })?;
        require(
            fs::symlink_metadata(&path)?.is_file(),
            "legacy isolation helper must be a regular file",
        )?;
        use sha2::{Digest, Sha256};
        let digest = hex::encode(Sha256::digest(fs::read(&path)?));
        require(
            digest == "f761dca1bface1c7619304bd6651e2d26531e5c251df15aa420e472ac3526195",
            "legacy isolation helper does not match the immutable comparison source",
        )?;
        Some(path)
    } else {
        None
    };
    let scanner = env::var_os("AI_COCKPIT_ISOLATION_BIN")
        .filter(|path| !path.is_empty())
        .map_or_else(|| repo.join("target/release/ai-cockpit"), PathBuf::from);
    if !executable(&scanner) {
        eprintln!("{MISSING_SCANNER}");
        return Ok(ExitCode::FAILURE);
    }
    let scratch = temporary_fixture()?;
    let runner = FixtureRunner {
        scanner: &scanner,
        helper: helper.as_deref(),
    };
    if let Err(error) = tree_fixture(&runner, scratch.path())
        .and_then(|()| source_fixture(&scanner, scratch.path()))
        .and_then(|()| fallback_fixture(&scanner, scratch.path()))
    {
        if let Some(failure) = error
            .get_ref()
            .and_then(|cause| cause.downcast_ref::<ChildFailure>())
        {
            return Ok(failure.exit_code());
        }
        return Err(error);
    }
    scratch.close()?;
    println!("isolation manifest regression checks passed");
    Ok(ExitCode::SUCCESS)
}
