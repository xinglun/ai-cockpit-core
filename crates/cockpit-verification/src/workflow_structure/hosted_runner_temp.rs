use std::{env, io, path::PathBuf};

pub(crate) fn hosted_runner_temp() -> io::Result<PathBuf> {
    env::var_os("RUNNER_TEMP")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "RUNNER_TEMP missing"))?
        .canonicalize()
}
