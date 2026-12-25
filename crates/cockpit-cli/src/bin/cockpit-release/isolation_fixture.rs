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
    use std::os::unix::fs::PermissionsExt;

    let parent = env::var_os("TMPDIR")
        .filter(|path| !path.is_empty())
        .map_or_else(|| PathBuf::from("/tmp"), PathBuf::from);
    tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .prefix("ai-cockpit-isolation-manifest-regression.")
        .rand_bytes(6)
        .tempdir_in(fs::canonicalize(parent)?)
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

fn compare_missing(scanner: &Path, root: &Path, scratch: &Path) -> io::Result<()> {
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
        Command::new(scanner)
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
    missing_line
        .ok_or_else(|| io::Error::other(format!("manifest lacks missing record: {relative}")))?;
    Ok(())
}

fn path_identity(path: &Path) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let metadata = fs::metadata(path)?;
    Ok((metadata.dev(), metadata.ino()))
}

fn containment_passes(scanner: &Path, root: &Path, manifest: &Path) -> io::Result<bool> {
    let result = Command::new(scanner)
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
fn tree_fixture(scanner: &Path, scratch: &Path) -> io::Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let root = scratch.join("tree");
    let before = scratch.join("tree-before");
    let after = scratch.join("tree-after");
    fs::create_dir_all(root.join("empty-directory"))?;
    fs::create_dir(root.join("nested"))?;
    fs::write(root.join("nested/file.txt"), b"alpha\n")?;
    symlink("nested/file.txt", root.join("file-link"))?;
    tree_manifest(scanner, &root, &before)?;
    let identity = path_identity(&root)?;
    fs::write(root.join("nested/identity.txt"), b"identity-stability\n")?;
    require(
        path_identity(&root)? == identity,
        "path identity changed after contents were written below the root",
    )?;
    let initial = records(&before)?;
    entry(&initial, "empty-directory", "directory")?;
    link_entry(&initial, "nested/file.txt", &root.join("nested/file.txt"))?;
    digest_entry(&root, &initial)?;
    require(
        containment_passes(scanner, &root, &before)?,
        "manifest rejected the in-root symlink target",
    )?;
    compare_missing(scanner, &root, scratch)?;

    fs::write(root.join("nested/file.txt"), b"beta\n")?;
    fs::set_permissions(
        root.join("empty-directory"),
        fs::Permissions::from_mode(0o700),
    )?;
    fs::remove_file(root.join("file-link"))?;
    symlink("nested", root.join("file-link"))?;
    fs::create_dir(root.join("new-directory"))?;
    tree_manifest(scanner, &root, &after)?;
    require(
        fs::read(&before)? != fs::read(&after)?,
        "manifest did not detect content, metadata, directory, and symlink mutations",
    )?;
    let mutated = records(&after)?;
    digest_entry(&root, &mutated)?;
    link_entry(&mutated, "nested", &root.join("nested"))?;
    entry(&mutated, "new-directory", "directory")?;

    symlink("missing-target", root.join("dangling-link"))?;
    tree_manifest(scanner, &root, &after)?;
    require(
        !containment_passes(scanner, &root, &after)?,
        "manifest accepted an unresolved symlink target",
    )?;
    fs::remove_file(root.join("dangling-link"))?;

    let outside = scratch.join("outside");
    fs::create_dir(&outside)?;
    symlink(&outside, root.join("outside-link"))?;
    tree_manifest(scanner, &root, &after)?;
    require(
        !containment_passes(scanner, &root, &after)?,
        "manifest accepted a symlink target outside its allowed root",
    )?;

    let malformed = scratch.join("malformed.manifest");
    fs::write(&malformed, b"not JSON\n")?;
    let independent_reader = env::current_exe()?;
    for (manifest, expected_code) in [(&before, 0), (&after, 1), (&malformed, 1)] {
        let result = Command::new(&independent_reader)
            .args(["isolation-manifest", "--root"])
            .arg(&root)
            .arg("--scanner")
            .arg(scanner)
            .arg("--check-containment-of")
            .arg(manifest)
            .output()?;
        require(
            result.status.code() == Some(expected_code)
                && (expected_code == 0 || (!result.stderr.is_empty() && result.stdout.is_empty())),
            "the Rust reader did not preserve the containment or parse outcome",
        )?;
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

const FIXTURE_DIRECTORY: &str = "AI_COCKPIT_PRIVATE_ISOLATION_FIXTURE_DIRECTORY";
const OLD_SCANNER: &str = "isolated-old-capability-probe";
const STRICT_SCANNER: &str = "isolated-strict-capability-probe";

pub(crate) fn scanner_fixture_entry() -> Option<ExitCode> {
    use std::{ffi::OsStr, os::unix::fs::PermissionsExt, os::unix::process::CommandExt};
    let executable = env::current_exe().ok()?;
    let parent = executable.parent()?;
    let directory = env::var_os(FIXTURE_DIRECTORY)?;
    if parent != Path::new(&directory)
        || !parent
            .file_name()?
            .as_encoded_bytes()
            .starts_with(b"ai-cockpit-isolation-manifest-regression.")
        || parent.metadata().ok()?.permissions().mode() & 0o077 != 0
    {
        return None;
    }
    let (help, strict) = match executable.file_name()?.to_str()? {
        OLD_SCANNER => ("Usage: isolation-manifest --root ROOT", false),
        STRICT_SCANNER => (
            "Usage: isolation-manifest --check-containment-of FILE",
            true,
        ),
        _ => return None,
    };
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    if arguments.first().map(|value| value.as_os_str()) != Some(OsStr::new("isolation-manifest")) {
        return None;
    }
    if arguments.len() == 2 && arguments[1] == "--help" {
        println!("{help}");
        return Some(ExitCode::SUCCESS);
    }
    let inside = |value: &std::ffi::OsString| {
        let path = Path::new(value);
        path.is_absolute()
            && path.starts_with(parent)
            && !path
                .components()
                .any(|part| part == std::path::Component::ParentDir)
    };
    let fixture_invocation = match arguments.as_slice() {
        [_, root_flag, root, check_flag, manifest] if strict => {
            root_flag == "--root"
                && check_flag == "--check-containment-of"
                && inside(root)
                && inside(manifest)
        }
        [
            _,
            root_flag,
            root,
            paths_flag,
            paths,
            output_flag,
            output,
            mask_flag,
            mask,
        ] if !strict => {
            root_flag == "--root"
                && paths_flag == "--paths-file"
                && output_flag == "--output"
                && mask_flag == "--mask-ancestors-of"
                && [root, paths, output].into_iter().all(inside)
                && mask == ".ai/omitted"
        }
        _ => false,
    };
    if !fixture_invocation {
        return Some(ExitCode::from(126));
    }
    if strict {
        return Some(ExitCode::from(73));
    }
    let Some(scanner) = env::var_os("AI_COCKPIT_ISOLATION_BIN") else {
        return Some(ExitCode::from(127));
    };
    let error = Command::new(&scanner).args(arguments).exec();
    eprintln!(
        "{}: {}: {error}",
        executable.display(),
        Path::new(&scanner).display()
    );
    Some(ExitCode::from(if error.kind() == io::ErrorKind::NotFound {
        127
    } else {
        126
    }))
}

fn native_scanner_fixture(executable: &Path, output: &Path) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    if fs::hard_link(executable, output).is_ok() {
        return Ok(());
    }
    let mut source = fs::File::open(executable)?;
    let mut destination = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(output)?;
    io::copy(&mut source, &mut destination)?;
    Ok(())
}

const NATIVE_FIXTURE_REQUIRED: &str =
    "isolation regression fixture must be the exact native release executable";

struct NativeScannerFixture<'a> {
    helper: &'a Path,
    image: &'a Path,
}

impl<'a> NativeScannerFixture<'a> {
    fn admit(helper: &'a Path, image: &'a Path) -> io::Result<Self> {
        let fixture = Self { helper, image };
        fixture.checked_path()?;
        Ok(fixture)
    }

    fn checked_path(&self) -> io::Result<&Path> {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        let expected = self.helper.symlink_metadata()?;
        let leaf = self.image.symlink_metadata()?;
        let denied = || io::Error::new(io::ErrorKind::InvalidData, NATIVE_FIXTURE_REQUIRED);
        if !expected.is_file()
            || !leaf.is_file()
            || leaf.permissions().mode() & 0o111 == 0
            || expected.len() != leaf.len()
        {
            return Err(denied());
        }
        if (expected.dev(), expected.ino()) != (leaf.dev(), leaf.ino()) {
            let digest =
                |path| cockpit_release::manifest::sha256_file(path).map_err(io::Error::other);
            if digest(self.helper)? != digest(self.image)? {
                return Err(denied());
            }
            let current = self.image.symlink_metadata()?;
            if (leaf.dev(), leaf.ino()) != (current.dev(), current.ino()) {
                return Err(denied());
            }
        }
        Ok(self.image)
    }
}

fn verify_execution_rejects_non_native_scanner(helper: &Path, scratch: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let negative = scratch.join("isolation-negative-scanner-data");
    let source = b"#!/bin/sh\nprintf 'unexpected fixture launch\n'\n";
    fs::write(&negative, source)?;
    fs::set_permissions(&negative, fs::Permissions::from_mode(0o700))?;
    let denied = NativeScannerFixture::admit(helper, &negative);
    require(
        denied.is_err_and(|error| {
            error.kind() == io::ErrorKind::InvalidData
                && error.to_string() == NATIVE_FIXTURE_REQUIRED
        }) && fs::read(&negative)? == source,
        "first-party shell scanner was not rejected before native command construction",
    )
}

fn fallback_fixture(scanner: &Path, scratch: &Path) -> io::Result<()> {
    use std::os::unix::fs::symlink;

    let helper = env::current_exe()?;
    verify_execution_rejects_non_native_scanner(&helper, scratch)?;
    let old = scratch.join(OLD_SCANNER);
    let strict = scratch.join(STRICT_SCANNER);
    for path in [&old, &strict] {
        native_scanner_fixture(&helper, path)?;
    }
    let old = NativeScannerFixture::admit(&helper, &old)?;
    let strict = NativeScannerFixture::admit(&helper, &strict)?;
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

    let command = |reader: &NativeScannerFixture| -> io::Result<Command> {
        let mut command = Command::new(&helper);
        command
            .env("AI_COCKPIT_ISOLATION_BIN", scanner)
            .env(FIXTURE_DIRECTORY, scratch);
        command
            .arg("isolation-manifest")
            .arg("--root")
            .arg(&source)
            .arg("--scanner")
            .arg(reader.checked_path()?);
        Ok(command)
    };
    success(
        "Rust adopter source fallback",
        command(&old)?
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
        command(&old)?
            .arg("--check-containment-of")
            .arg(&fallback)
            .output()?,
    )?;
    let strict_rejection = command(&strict)?
        .arg("--check-containment-of")
        .arg(&fallback)
        .output()?;
    require(
        strict_rejection.status.code() == Some(73),
        "native containment rejection was retried",
    )?;
    let malformed = scratch.join("fallback-malformed-manifest");
    fs::write(&malformed, b"not JSON\n")?;
    let rejection = command(&old)?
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
pub(crate) fn run(repo: &Path) -> io::Result<ExitCode> {
    let repo = fs::canonicalize(repo)?;
    let scanner = env::var_os("AI_COCKPIT_ISOLATION_BIN")
        .filter(|path| !path.is_empty())
        .map_or_else(|| repo.join("target/release/ai-cockpit"), PathBuf::from);
    if !executable(&scanner) {
        eprintln!("{MISSING_SCANNER}");
        return Ok(ExitCode::FAILURE);
    }
    let scratch = temporary_fixture()?;
    if let Err(error) = tree_fixture(&scanner, scratch.path())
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
