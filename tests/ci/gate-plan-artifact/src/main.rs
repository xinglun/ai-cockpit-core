use anyhow::{Context, Result, bail, ensure};
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::Path,
};
use zip::ZipArchive;

#[path = "../../../../crates/cockpit-cli/src/zip_directory.rs"]
mod zip_directory;
use zip_directory::verify_directory_count;

const MIB: u64 = 1024 * 1024;
const ARCHIVE_LIMIT: u64 = 512 * MIB;
const BINARIES: [&str; 3] = [
    "release/cockpit-runtime-shadow-policy",
    "release/cockpit-process-observer-test-runner",
    "release/ai-cockpit",
];
const FILES: [(&str, u64); 8] = [
    (BINARIES[2], 256 * MIB),
    ("release/ai-cockpit.sha256", 65),
    (BINARIES[0], 128 * MIB),
    ("release/cockpit-runtime-shadow-policy.sha256", 65),
    (BINARIES[1], 128 * MIB),
    ("release/cockpit-process-observer-test-runner.sha256", 65),
    ("quality-selection.json", MIB),
    ("quality-route.json", MIB),
];

fn main() {
    if let Err(error) = run() {
        eprintln!("{error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut arguments = env::args_os().skip(1);
    let downloads = arguments
        .next()
        .context("missing gate-plan download directory")?;
    let checkout = arguments
        .next()
        .context("missing gate-plan checkout directory")?;
    let outputs = arguments
        .next()
        .context("missing gate-plan GitHub output path")?;
    let hash_binder = match arguments.next() {
        None => false,
        Some(argument) if argument == "--identify-tested-impact-binder" => true,
        _ => bail!("unexpected gate-plan extraction argument"),
    };
    ensure!(
        arguments.next().is_none(),
        "unexpected gate-plan extraction argument"
    );
    let observer_digest = extract(Path::new(&downloads), Path::new(&checkout))?;
    let mut output = fs::OpenOptions::new()
        .append(true)
        .open(outputs)
        .context("open gate-plan GitHub output")?;
    writeln!(output, "observer_runner_sha256={observer_digest}")?;
    if hash_binder && let Ok(digest) = tested_impact_binder_sha256() {
        writeln!(output, "tested_impact_binder_sha256={digest}")?;
    }
    Ok(())
}

fn tested_impact_binder_sha256() -> Result<String> {
    let executable = env::current_exe()?;
    let directory = Dir::open_ambient_dir(
        executable
            .parent()
            .context("trusted tool directory missing")?,
        ambient_authority(),
    )?;
    let name = "cockpit-ci-revision-binding";
    ensure!(
        directory.symlink_metadata(name)?.is_file(),
        "tested-impact binder must be regular"
    );
    let file = directory.open_with(
        name,
        OpenOptions::new().read(true).follow(FollowSymlinks::No),
    )?;
    let metadata = file.metadata()?;
    let limit = 128 * MIB;
    ensure!(
        metadata.is_file() && metadata.len() <= limit,
        "tested-impact binder exceeds boundary"
    );
    let mut hasher = Sha256::new();
    let bytes = io::copy(&mut file.take(limit + 1), &mut hasher)?;
    ensure!(
        bytes == metadata.len(),
        "tested-impact binder length changed"
    );
    Ok(format!("{:x}", hasher.finalize()))
}

fn open_download(downloads: &Path) -> Result<fs::File> {
    let parent = downloads
        .parent()
        .context("missing download directory parent")?;
    let name = downloads
        .file_name()
        .context("missing download directory name")?;
    let regular_archive = || "one regular downloaded gate-plan archive is required";
    let directory = Dir::open_ambient_dir(parent, ambient_authority())?
        .open_dir_nofollow(name)
        .with_context(regular_archive)?;
    let mut entries = directory.entries()?;
    let entry = entries.next().transpose()?.context(regular_archive())?;
    ensure!(
        entries.next().is_none() && entry.file_type()?.is_file(),
        "{}",
        regular_archive()
    );
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    let file = directory
        .open_with(entry.file_name(), &options)
        .with_context(regular_archive)?;
    let metadata = file.metadata()?;
    ensure!(metadata.is_file(), "{}", regular_archive());
    ensure!(
        metadata.len() <= ARCHIVE_LIMIT,
        "gate-plan archive exceeds the size limit"
    );
    Ok(file.into_std())
}

fn extract(downloads: &Path, checkout: &Path) -> Result<String> {
    let mut file = open_download(downloads)?;
    let mut archive = ZipArchive::new(&mut file).context("invalid gate-plan archive")?;
    let unique_count = archive.len();
    ensure!(
        (FILES.len()..=FILES.len() + 1).contains(&unique_count),
        "gate-plan archive file identities do not match"
    );
    let central_start = archive.central_directory_start();
    ensure!(
        !archive
            .has_overlapping_files()
            .context("invalid gate-plan archive")?,
        "gate-plan archive file identities do not match"
    );
    let staged = tempfile::tempdir().context("create private gate-plan staging directory")?;
    fs::create_dir(staged.path().join("release"))?;
    let mut found = [false; FILES.len()];
    for index in 0..unique_count {
        let mut entry = archive
            .by_index(index)
            .context("gate-plan archive checksum failed")?;
        let file_type = entry.unix_mode().map_or(0, |mode| mode & 0o170000);
        ensure!(
            file_type != 0o120000,
            "gate-plan archive contains a symbolic link"
        );
        if entry.is_dir() {
            ensure!(
                entry.name_raw() == b"release/"
                    && matches!(file_type, 0 | 0o040000)
                    && entry.size() == 0,
                "gate-plan archive file identities do not match"
            );
            let mut empty = [0];
            ensure!(
                entry
                    .read(&mut empty)
                    .context("gate-plan archive checksum failed")?
                    == 0,
                "gate-plan release directory is not empty"
            );
            continue;
        }
        let (slot, &(name, limit)) = FILES
            .iter()
            .enumerate()
            .find(|(_, (name, _))| entry.name_raw() == name.as_bytes())
            .context("gate-plan archive file identities do not match")?;
        ensure!(
            !found[slot] && matches!(file_type, 0 | 0o100000),
            "gate-plan archive file identities do not match"
        );
        found[slot] = true;
        let size = entry.size();
        ensure!(
            size <= limit,
            "{name} exceeds the gate-plan member size limit"
        );
        let mut output = fs::File::create_new(staged.path().join(name))?;
        let written = io::copy(&mut entry.take(limit + 1), &mut output)
            .context("gate-plan archive checksum failed")?;
        ensure!(written == size, "gate-plan archive checksum failed");
    }
    ensure!(
        found.into_iter().all(|present| present),
        "gate-plan archive file identities do not match"
    );
    verify_directory_count(archive.into_inner(), central_start, unique_count)
        .context("gate-plan archive file identities do not match")?;

    let mut observer_digest = String::new();
    for binary in BINARIES {
        let expected = fs::read(staged.path().join(format!("{binary}.sha256")))?;
        let mut input = fs::File::open(staged.path().join(binary))?;
        let mut digest = Sha256::new();
        io::copy(&mut input, &mut digest)?;
        let actual = format!("{}\n", hex::encode(digest.finalize()));
        ensure!(
            expected == actual.as_bytes(),
            "{binary} SHA-256 does not match the route build"
        );
        if binary == BINARIES[1] {
            observer_digest = actual.trim_end().to_owned();
        }
    }

    let checkout = Dir::open_ambient_dir(checkout, ambient_authority())?;
    let target = output_dir(&checkout, "target")?;
    let release = output_dir(&target, "release")?;
    for (name, _) in FILES {
        let (directory, name) = output_location(&target, &release, name);
        match directory.symlink_metadata(name) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Ok(_) => bail!("gate-plan destination already exists: {name}"),
            Err(error) => return Err(error).context("inspect gate-plan destination"),
        }
    }
    for (name, _) in FILES {
        let mut input = fs::File::open(staged.path().join(name))?;
        let (directory, member) = output_location(&target, &release, name);
        let mut output = directory
            .open_with(member, OpenOptions::new().write(true).create_new(true))
            .with_context(|| format!("create gate-plan destination: {name}"))?;
        io::copy(&mut input, &mut output)
            .with_context(|| format!("write gate-plan destination: {name}"))?;
        #[cfg(unix)]
        if name == FILES[0].0 || BINARIES.contains(&name) {
            use std::os::unix::fs::PermissionsExt;
            output.set_permissions(cap_std::fs::Permissions::from_std(
                fs::Permissions::from_mode(0o700),
            ))?;
        }
    }
    Ok(observer_digest)
}

fn output_dir(parent: &Dir, name: &str) -> Result<Dir> {
    match parent.create_dir(name) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error).context("create gate-plan destination directory"),
    }
    parent
        .open_dir_nofollow(name)
        .context("gate-plan destination must not be a symlink")
}

fn output_location<'a>(
    target: &'a Dir,
    release: &'a Dir,
    name: &'static str,
) -> (&'a Dir, &'static str) {
    match name.strip_prefix("release/") {
        Some(name) => (release, name),
        None => (target, name),
    }
}
