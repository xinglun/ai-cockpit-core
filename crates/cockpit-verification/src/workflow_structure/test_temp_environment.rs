#[path = "hosted_runner_temp.rs"]
mod hosted_runner_temp;
use std::{
    env, fs, io,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) fn mac_test_temp_root(hosted: bool) -> io::Result<PathBuf> {
    let root = if hosted {
        hosted_runner_temp::hosted_runner_temp()?
    } else {
        env::temp_dir().canonicalize()?
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let probe = root.join(format!(".cockpit-temp-write-{}-{now}", std::process::id()));
    drop(fs::File::create_new(&probe)?);
    fs::remove_file(probe)?;
    Ok(root)
}
