use super::*;
use std::io::{Read, Write};

pub(super) fn executable(root: &Path) -> PathBuf {
    root.join("rustup-bin/rustup")
}

fn valid_digest(expected: &str) -> bool {
    expected.strip_prefix("sha256:").is_some_and(|tail| {
        tail.len() == 64
            && tail
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

fn pinned_bytes(path: &Path, expected: &str) -> Result<Vec<u8>> {
    ensure!(
        valid_digest(expected),
        "invalid approved Rustup executable digest"
    );
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        path.is_absolute()
            && path.canonicalize()? == path
            && path.file_name().is_some_and(|name| name == "rustup")
            && metadata.is_file()
            && metadata.len() > 0
            && metadata.len() <= LIMIT,
        "proof Rustup must be a bounded canonical executable"
    );
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == metadata.len()
            && format!("sha256:{:x}", Sha256::digest(&bytes)) == expected,
        "approved proof Rustup executable bytes changed"
    );
    Ok(bytes)
}

pub(super) fn stage(root: &Path, reviewed: &Path, expected: &str) -> Result<PathBuf> {
    ensure!(
        !reviewed.starts_with(root),
        "approved Rustup must be independent of the private proof stage"
    );
    let bytes = pinned_bytes(reviewed, expected)?;
    let path = executable(root);
    let directory = path.parent().context("private Rustup parent")?;
    fs::create_dir(directory)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
    }
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    output.write_all(&bytes)?;
    drop(output);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o500))?;
    }
    validate(root, expected)?;
    Ok(path)
}

pub(super) fn validate(root: &Path, expected: &str) -> Result<PathBuf> {
    let path = executable(root);
    let directory = path.parent().context("private Rustup parent")?;
    let names = fs::read_dir(directory)?
        .map(|entry| entry.map(|item| item.file_name()))
        .collect::<std::io::Result<Vec<_>>>()?;
    ensure!(
        directory.canonicalize()? == directory
            && fs::symlink_metadata(directory)?.is_dir()
            && names.as_slice() == [std::ffi::OsString::from("rustup")],
        "proof launcher directory must contain only the bound Rustup executable"
    );
    pinned_bytes(&path, expected)?;
    Ok(path)
}

fn exact_installed_path(stdout: &[u8], expected: &Path) -> bool {
    std::str::from_utf8(stdout)
        .ok()
        .and_then(|text| text.strip_suffix('\n'))
        .filter(|line| !line.contains(['\r', '\n', '\0']))
        .is_some_and(|line| Path::new(line) == expected)
}

pub(super) fn require_installed(
    root: &Path,
    path: &Path,
    verifier: &Verifier,
    rust_bin: &Path,
    deadline: Deadline,
) -> Result<()> {
    let pinned_toolchain = toolchain(verifier);
    for leaf in ["cargo", "rustc"] {
        let expected = rust_bin.join(leaf);
        let mut cmd = Command::new(path);
        cmd.env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", root)
            .env("CARGO_NET_OFFLINE", "true")
            .args(["which", "--toolchain", &pinned_toolchain, leaf]);
        isolated_rust(&mut cmd, root);
        let output = check_output_until(
            &mut cmd,
            "resolve staged proof Rust via pinned Rustup",
            deadline,
        )?;
        ensure!(
            output.stderr.is_empty()
                && exact_installed_path(&output.stdout, &expected)
                && expected.canonicalize()? == expected,
            "Rustup does not resolve the already staged exact proof compiler/toolchain"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_rustup_stage_requires_approved_bytes_and_no_other_launcher() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().canonicalize().unwrap();
        let reviewed = root.join("rustup");
        let scratch = root.join("scratch");
        let wrong_scratch = root.join("wrong");
        fs::create_dir(&scratch).unwrap();
        fs::create_dir(&wrong_scratch).unwrap();
        fs::write(&reviewed, b"approved Rustup synthetic bytes").unwrap();
        let actual = format!("sha256:{:x}", Sha256::digest(fs::read(&reviewed).unwrap()));
        let wrong = format!("sha256:{}", "0".repeat(64));
        assert!(stage(&wrong_scratch, &reviewed, &wrong).is_err());
        let copied = stage(&scratch, &reviewed, &actual).unwrap();
        assert_eq!(validate(&scratch, &actual).unwrap(), copied);
        assert!(validate(&scratch, &wrong).is_err());
        let extra = copied.with_file_name("foreign-tool");
        fs::write(&extra, b"unexpected launcher").unwrap();
        assert!(validate(&scratch, &actual).is_err());
        fs::remove_file(extra).unwrap();
        assert!(validate(&scratch, &actual).is_ok());
    }

    #[test]
    fn installed_toolchain_output_requires_exact_path_and_single_receipt_line() {
        let expected = Path::new("/proof/rustup/toolchains/exact/bin/cargo");
        assert!(exact_installed_path(
            b"/proof/rustup/toolchains/exact/bin/cargo\n",
            expected
        ));
        for output in [
            b"/proof/rustup/toolchains/foreign/bin/cargo\n".as_slice(),
            b"/proof/rustup/toolchains/exact/bin/rustc\n",
            b"/proof/rustup/toolchains/exact/bin/cargo\r\n",
            b"/proof/rustup/toolchains/exact/bin/cargo",
            b"/proof/rustup/toolchains/exact/bin/cargo\nextra\n",
        ] {
            assert!(!exact_installed_path(output, expected));
        }
    }
}
