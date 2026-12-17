use super::{Result, append_path, mac_rust_tools, path};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

const LOCK: &str = include_str!("../../../rust-toolchain.toml");

pub(super) fn export() -> Result<()> {
    let expected_target = env::var("RELEASE_TEST_TARGET")?;
    let pin = mac_rust_tools::channel(LOCK)?;
    let cargo = mac_rust_tools::installed(pin, "cargo")?;
    let rustc = mac_rust_tools::installed(pin, "rustc")?;
    let rustdoc = mac_rust_tools::installed(pin, "rustdoc")?;
    for (name, executable) in [("cargo", &cargo), ("rustc", &rustc), ("rustdoc", &rustdoc)] {
        mac_rust_tools::check_version(executable, name, pin)?;
    }
    let sysroot = read_rustc(&rustc, &["--print", "sysroot"])?;
    let (bin, rustup) = checked_toolchain_paths(&cargo, &rustc, &rustdoc, &sysroot)?;
    let version = read_rustc(&rustc, &["-vV"])?;
    check_target(&version, &expected_target)?;

    if let Some(installed_home) = env::var_os("RUSTUP_HOME")
        && PathBuf::from(installed_home).canonicalize()? != rustup
    {
        return Err("installed Rustup home differs from the exact native toolchain".into());
    }
    append_path("GITHUB_ENV", "REVIEWED_NATIVE_CARGO", &cargo, "")?;
    append_path("GITHUB_ENV", "REVIEWED_NATIVE_RUSTUP_HOME", &rustup, "")?;
    append_path("GITHUB_ENV", "RUSTC", &rustc, "")?;
    append_path("GITHUB_ENV", "RUSTDOC", &rustdoc, "")?;
    append_path("GITHUB_ENV", "RUSTUP_AUTO_INSTALL", Path::new("0"), "")?;
    let bin = bin
        .to_str()
        .ok_or("native compiler bin path is not UTF-8")?;
    if bin.contains(['\r', '\n']) {
        return Err("native compiler bin path must be one line".into());
    }
    writeln!(
        fs::OpenOptions::new()
            .append(true)
            .open(path("GITHUB_PATH")?)?,
        "{bin}"
    )?;
    Ok(())
}

fn read_rustc(executable: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new(executable).args(args).output()?;
    if !output.status.success() || !output.stderr.is_empty() {
        return Err("could not observe direct native Rust compiler".into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

fn checked_toolchain_paths(
    cargo: &Path,
    rustc: &Path,
    rustdoc: &Path,
    sysroot_output: &str,
) -> Result<(PathBuf, PathBuf)> {
    let sysroot = sysroot_output
        .strip_suffix("\r\n")
        .or_else(|| sysroot_output.strip_suffix('\n'))
        .filter(|line| !line.contains(['\r', '\n', '\0']))
        .map(Path::new)
        .filter(|path| path.is_absolute())
        .ok_or("compiler did not report one absolute native sysroot")?
        .canonicalize()?;
    let bin = sysroot.join("bin");
    for (path, binary) in [(cargo, "cargo"), (rustc, "rustc"), (rustdoc, "rustdoc")] {
        let name = format!("{binary}{}", env::consts::EXE_SUFFIX);
        if !path.is_file() || path != bin.join(name) {
            return Err(
                "native Cargo, rustc and rustdoc are not one sysroot's concrete binaries".into(),
            );
        }
    }
    let home = sysroot
        .parent()
        .filter(|p| p.file_name().is_some_and(|name| name == "toolchains"))
        .and_then(Path::parent)
        .filter(|p| p.is_dir())
        .ok_or("native sysroot is not inside the observed Rustup home")?;
    Ok((bin, home.to_owned()))
}

fn check_target(version: &str, expected: &str) -> Result<()> {
    let mut hosts = version
        .lines()
        .filter_map(|line| line.strip_prefix("host: "));
    if expected.is_empty() || hosts.next() != Some(expected) || hosts.next().is_some() {
        return Err(
            "native Rust compiler host does not match the requested Release test target".into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_one_exact_native_host_before_exporting_tool_variables() {
        assert!(check_target("host: x86_64-apple-darwin\n", "x86_64-apple-darwin").is_ok());
        assert!(check_target("host: x86_64-apple-darwin\n", "aarch64-apple-darwin").is_err());
        assert!(
            check_target(
                "host: x86_64-apple-darwin\nhost: x86_64-apple-darwin\n",
                "x86_64-apple-darwin"
            )
            .is_err()
        );
        assert!(check_target("rustc 1.100.1\n", "x86_64-apple-darwin").is_err());
    }
}
