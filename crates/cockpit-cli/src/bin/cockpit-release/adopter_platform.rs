use std::{
    io,
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Output},
};

#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(windows)]
static NATIVE_ACCEPTANCE: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static CONSOLE_INTERRUPTED: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
pub(crate) struct NativeAcceptance;

#[cfg(windows)]
impl NativeAcceptance {
    pub(crate) fn enter() -> anyhow::Result<Self> {
        use anyhow::Context;

        ctrlc::try_set_handler(|| CONSOLE_INTERRUPTED.store(true, Ordering::SeqCst))
            .context("install native Windows adopter console interruption handler")?;
        NATIVE_ACCEPTANCE.store(true, Ordering::Relaxed);
        Ok(Self)
    }
}

#[cfg(windows)]
impl Drop for NativeAcceptance {
    fn drop(&mut self) {
        NATIVE_ACCEPTANCE.store(false, Ordering::Relaxed);
    }
}

#[cfg(windows)]
pub(crate) fn native_windows_acceptance() -> bool {
    NATIVE_ACCEPTANCE.load(Ordering::Relaxed)
}

pub(crate) fn interruption_status() -> Option<u8> {
    #[cfg(unix)]
    return cockpit_verification::composition::OwnerInterruptionGuard::received_signal()
        .map(|signal| u8::try_from(128 + signal).unwrap_or(1));
    #[cfg(windows)]
    return (native_windows_acceptance() && console_interrupted()).then_some(130);
    #[cfg(not(any(unix, windows)))]
    None
}

#[cfg(windows)]
pub(crate) fn console_interrupted() -> bool {
    CONSOLE_INTERRUPTED.load(Ordering::SeqCst)
}

#[cfg(windows)]
pub(crate) fn local_drive(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    path.is_absolute()
        && matches!(path.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
}

pub(crate) fn canonical_command_path(path: &Path) -> io::Result<PathBuf> {
    #[cfg(windows)]
    if native_windows_acceptance() && !local_drive(&std::path::absolute(path)?) {
        return Err(local_path_required());
    }
    let canonical = path.canonicalize()?;
    #[cfg(windows)]
    {
        use std::{
            ffi::OsString,
            os::windows::ffi::{OsStrExt, OsStringExt},
            path::{Component, Prefix},
        };
        if !native_windows_acceptance() {
            return Ok(canonical);
        }
        if matches!(canonical.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_)))
        {
            return Ok(canonical);
        }
        if !matches!(canonical.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::VerbatimDisk(_)))
        {
            return Err(local_path_required());
        }
        let units: Vec<u16> = canonical.as_os_str().encode_wide().collect();
        let normal = PathBuf::from(OsString::from_wide(&units[4..]));
        if normal.canonicalize()? != canonical {
            return Err(io::Error::other(
                "Windows process path did not preserve the canonical target",
            ));
        }
        Ok(normal)
    }
    #[cfg(not(windows))]
    Ok(canonical)
}

#[cfg(windows)]
pub(crate) fn require_local_path(path: &Path) -> io::Result<()> {
    let absolute = std::path::absolute(path)?;
    if !local_drive(&absolute) {
        return Err(local_path_required());
    }
    for ancestor in absolute.ancestors() {
        match std::fs::symlink_metadata(ancestor) {
            Ok(_) => return canonical_command_path(ancestor).map(|_| ()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "acceptance drive is unavailable",
    ))
}

#[cfg(windows)]
fn local_path_required() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "native Windows acceptance requires a local drive path",
    )
}

pub(crate) fn output(command: &mut Command) -> io::Result<Output> {
    #[cfg(windows)]
    if native_windows_acceptance() {
        return cockpit_verification::output_owned_windows_command(command, console_interrupted);
    }
    command.output()
}

pub(crate) fn status(command: &mut Command) -> io::Result<ExitStatus> {
    #[cfg(windows)]
    if native_windows_acceptance() {
        return cockpit_verification::wait_owned_windows_command(command, console_interrupted);
    }
    command.status()
}

pub(crate) fn isolate_platform(
    command: &mut Command,
    _home: &Path,
    _xdg: &Path,
    _temporary: &Path,
) {
    #[cfg(windows)]
    if native_windows_acceptance() {
        if let Some(system_root) = std::env::var_os("SystemRoot") {
            command
                .env("SystemRoot", &system_root)
                .env("WINDIR", system_root);
        }
        command
            .env("USERPROFILE", _home)
            .env("APPDATA", _xdg)
            .env("LOCALAPPDATA", _xdg)
            .env("TEMP", _temporary)
            .env("TMP", _temporary)
            .env("GIT_CONFIG_GLOBAL", _home.join(".gitconfig"));
        return;
    }
    command.env("GIT_CONFIG_GLOBAL", "/dev/null");
}
