use super::*;
use std::io::Read;

const RUSTUP_URL: &str =
    "https://static.rust-lang.org/rustup/archive/1.29.0/x86_64-unknown-linux-gnu/rustup-init";
pub(super) const RUSTUP_DIGEST: &str =
    "sha256:4acc9acc76d5079515b46346a485974457b5a79893cfb01112423c89aeb5aa10";

const MAX_DOWNLOAD_BYTES: u64 = 32 * 1024 * 1024;
const DOWNLOAD_SECONDS: u64 = 60;

fn download_command(destination: &Path) -> Command {
    let mut command = Command::new("/usr/bin/curl");
    command
        .env_clear()
        .args([
            "--disable",
            "--proto",
            "=https",
            "--fail",
            "--silent",
            "--show-error",
            "--max-time",
        ])
        .arg(DOWNLOAD_SECONDS.to_string())
        .arg("--max-filesize")
        .arg(MAX_DOWNLOAD_BYTES.to_string())
        .arg("--output")
        .arg(destination)
        .arg(RUSTUP_URL);
    command
}

fn reject_host_overrides(is_set: impl Fn(&str) -> bool) -> Result<()> {
    for name in ["VERIFICATION_PROOF_RUSTUP_SHA256", "RUSTUP_FORCE_ARG0"] {
        ensure!(
            !is_set(name),
            "hosted proof launcher refuses override {name}"
        );
    }
    Ok(())
}

pub(super) fn prepare(parent: &Path) -> Result<tempfile::TempDir> {
    reject_host_overrides(|name| env::var_os(name).is_some())?;
    prepare_with(parent, |destination| {
        let output = check_output_until(
            &mut download_command(destination),
            "download pinned official Rustup launcher",
            Deadline::after(Duration::from_secs(DOWNLOAD_SECONDS)),
        )?;
        ensure!(
            output.stdout.is_empty() && output.stderr.is_empty(),
            "inconclusive official Rustup download"
        );
        Ok(())
    })
}

pub(super) fn private_dir(parent: &Path, prefix: &str) -> Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(prefix);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    Ok(builder.tempdir_in(parent)?)
}

fn prepare_with(
    parent: &Path,
    fetch: impl FnOnce(&Path) -> Result<()>,
) -> Result<tempfile::TempDir> {
    let temp = private_dir(parent, "cockpit-proof-rustup-")?;
    ensure!(
        temp.path().canonicalize()? == temp.path(),
        "official Rustup directory is not canonical"
    );
    let destination = temp.path().join("rustup");
    tempfile::NamedTempFile::new_in(temp.path())?.persist_noclobber(&destination)?;
    fetch(&destination)?;
    let metadata = fs::symlink_metadata(&destination)?;
    ensure!(
        metadata.is_file()
            && destination.canonicalize()? == destination
            && (1..=MAX_DOWNLOAD_BYTES).contains(&metadata.len()),
        "official Rustup input must be a private regular download"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            metadata.permissions().mode() & 0o777 == 0o600
                && fs::metadata(temp.path())?.permissions().mode() & 0o777 == 0o700,
            "official Rustup download and directory must remain private and download non-executable"
        );
    }
    let mut bytes = Vec::new();
    fs::File::open(&destination)?
        .take(MAX_DOWNLOAD_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == metadata.len()
            && format!("sha256:{:x}", Sha256::digest(&bytes)) == RUSTUP_DIGEST,
        "official Rustup bytes did not match the pinned digest"
    );
    Ok(temp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn official_download_is_fixed_bounded_https_and_ignores_host_configuration() {
        let command = download_command(Path::new("/private/rustup"));
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(command.get_program(), "/usr/bin/curl");
        assert_eq!(args.first().and_then(|arg| arg.to_str()), Some("--disable"));
        assert_eq!(args.last().and_then(|arg| arg.to_str()), Some(RUSTUP_URL));
        assert!(args.windows(2).any(|pair| pair == ["--proto", "=https"]));
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--max-filesize", "33554432"])
        );
        assert!(!args.iter().any(|arg| *arg == "--location"));
        assert_eq!(command.get_envs().count(), 0);
        assert_eq!(
            RUSTUP_DIGEST,
            "sha256:4acc9acc76d5079515b46346a485974457b5a79893cfb01112423c89aeb5aa10"
        );
    }

    #[test]
    fn legacy_digest_and_argv_zero_overrides_are_refused() {
        for name in ["VERIFICATION_PROOF_RUSTUP_SHA256", "RUSTUP_FORCE_ARG0"] {
            let error = reject_host_overrides(|var| var == name).unwrap_err();
            assert!(error.to_string().contains(name));
        }
        assert!(reject_host_overrides(|_| false).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn corrupt_or_replaced_download_is_refused_and_remains_non_executable() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().canonicalize().unwrap();
        let corrupt = prepare_with(&root, |file| {
            assert_eq!(file.file_name().unwrap(), "rustup");
            assert_eq!(fs::metadata(file)?.permissions().mode() & 0o777, 0o600);
            assert_eq!(
                fs::metadata(file.parent().unwrap())?.permissions().mode() & 0o777,
                0o700
            );
            fs::write(file, b"not the pinned official launcher")?;
            Ok(())
        })
        .unwrap_err();
        assert!(
            corrupt
                .to_string()
                .contains("official Rustup bytes did not match")
        );

        let outside = root.join("outside");
        fs::write(&outside, b"outside the private launch directory").unwrap();
        let replaced = prepare_with(&root, |file| {
            fs::remove_file(file)?;
            symlink(&outside, file)?;
            Ok(())
        })
        .unwrap_err();
        assert!(replaced.to_string().contains("private regular download"));
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
    }
}
