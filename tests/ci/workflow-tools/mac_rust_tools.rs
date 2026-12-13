use super::*;

const TOOLCHAIN_LOCK: &str = include_str!("../../../rust-toolchain.toml");

pub(super) struct Tools {
    cargo: PathBuf,
    rustc: PathBuf,
    rustup_toolchain: String,
}

fn channel(lock: &str) -> Result<&str> {
    let mut channels = lock
        .lines()
        .filter_map(|line| line.trim().strip_prefix("channel"));
    let channel = channels
        .next()
        .and_then(|entry| entry.trim_start().strip_prefix('='))
        .map(str::trim)
        .and_then(|entry| entry.strip_prefix('"')?.strip_suffix('"'))
        .ok_or("Mac Rust toolchain lock has no exact channel")?;
    let parts = channel.split('.').collect::<Vec<_>>();
    if channels.next().is_some()
        || parts.len() != 3
        || parts
            .iter()
            .any(|part| part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return Err("Mac Rust toolchain lock must contain one exact numeric channel".into());
    }
    Ok(channel)
}

fn installed(pin: &str, binary: &str) -> Result<PathBuf> {
    let output = Command::new("rustup")
        .args(["which", "--toolchain", pin, binary])
        .output()?;
    if !output.status.success() {
        return Err(format!("installed Mac Rust {pin} {binary} unavailable").into());
    }
    let resolved = Path::new(std::str::from_utf8(&output.stdout)?.trim_end());
    if !resolved.is_absolute() {
        return Err(format!("installed Mac Rust {binary} path is not absolute").into());
    }
    Ok(resolved.canonicalize()?)
}

fn check_version(path: &Path, binary: &str, pin: &str) -> Result<()> {
    let output = Command::new(path).arg("--version").output()?;
    let mut words = std::str::from_utf8(&output.stdout)?.split_whitespace();
    if !output.status.success() || words.next() != Some(binary) || words.next() != Some(pin) {
        return Err(format!("installed Mac {binary} does not match Rust {pin}").into());
    }
    Ok(())
}

fn active_toolchain(pin: &str, rustc: &Path) -> Result<String> {
    let expected = rustc
        .parent()
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .ok_or("installed Mac rustc does not have a Rustup toolchain identity")?;
    let output = Command::new("rustup")
        .args(["show", "active-toolchain"])
        .env("RUSTUP_TOOLCHAIN", pin)
        .output()?;
    let active = std::str::from_utf8(&output.stdout)?
        .split_whitespace()
        .next()
        .unwrap_or_default();
    if !output.status.success() || active != expected {
        return Err(format!(
            "installed Mac Rustup selector does not resolve Rust {pin}; check the runner's prepared toolchain"
        )
        .into());
    }
    Ok(active.to_owned())
}

impl Tools {
    pub(super) fn resolve() -> Result<Self> {
        let pin = channel(TOOLCHAIN_LOCK)?;
        let cargo = installed(pin, "cargo")?;
        let rustc = installed(pin, "rustc")?;
        if cargo.parent() != rustc.parent()
            || cargo.file_name().and_then(|name| name.to_str()) != Some("cargo")
            || rustc.file_name().and_then(|name| name.to_str()) != Some("rustc")
        {
            return Err("installed Mac Cargo and rustc are not a native toolchain pair".into());
        }
        check_version(&cargo, "cargo", pin)?;
        check_version(&rustc, "rustc", pin)?;
        let rustup_toolchain = active_toolchain(pin, &rustc)?;
        Ok(Self {
            cargo,
            rustc,
            rustup_toolchain,
        })
    }

    pub(super) fn cargo_command(&self) -> Command {
        let mut command = Command::new(&self.cargo);
        command
            .env("RUSTC", &self.rustc)
            .env("RUSTUP_TOOLCHAIN", &self.rustup_toolchain);
        command
    }

    pub(super) fn export(&self) -> Result<()> {
        let directory = self
            .cargo
            .parent()
            .and_then(Path::to_str)
            .ok_or("Mac Rust toolchain directory is not UTF-8")?;
        if directory.contains(['\r', '\n']) {
            return Err("Mac Rust toolchain directory must be a single line".into());
        }
        append_path("GITHUB_ENV", "CI_MAC_CARGO", &self.cargo, "")?;
        append_path("GITHUB_ENV", "RUSTC", &self.rustc, "")?;
        append_path(
            "GITHUB_ENV",
            "RUSTUP_TOOLCHAIN",
            Path::new(&self.rustup_toolchain),
            "",
        )?;
        writeln!(
            fs::OpenOptions::new()
                .append(true)
                .open(path("GITHUB_PATH")?)?,
            "{directory}"
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn immutable_lock_requires_one_specific_version() {
        assert!(channel(TOOLCHAIN_LOCK).is_ok());
        assert_eq!(
            channel("[toolchain]\nchannel = \"1.100.1\"").unwrap(),
            "1.100.1"
        );
        for invalid in [
            "",
            "channel = \"stable\"",
            "channel = \"1.100\"",
            "channel = \"1.100.1\"\nchannel = \"1.100.2\"",
        ] {
            assert!(channel(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn cargo_command_is_bound_to_the_paired_compiler() {
        let rust = Tools {
            cargo: "/native rust/bin/cargo".into(),
            rustc: "/native rust/bin/rustc".into(),
            rustup_toolchain: "1.100.1-x86_64-apple-darwin".into(),
        };
        let command = rust.cargo_command();
        assert_eq!(command.get_program(), rust.cargo);
        assert_eq!(
            command.get_envs().collect::<Vec<_>>(),
            [
                (std::ffi::OsStr::new("RUSTC"), Some(rust.rustc.as_os_str())),
                (
                    std::ffi::OsStr::new("RUSTUP_TOOLCHAIN"),
                    Some(std::ffi::OsStr::new(&rust.rustup_toolchain)),
                ),
            ],
        );
    }
}
