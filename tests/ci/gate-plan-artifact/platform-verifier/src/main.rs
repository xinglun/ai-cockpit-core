use anyhow::{Context, Result, ensure};
use std::{env, path::Path};

fn verify() -> Result<()> {
    let root = env::var_os("GITHUB_WORKSPACE").context("GITHUB_WORKSPACE missing")?;
    ensure!(
        env::args_os().nth(1).is_none(),
        "unexpected release helper arguments"
    );
    let target = env::var("TARGET").context("release build target missing")?;
    cockpit_release_platform_verifier::verify(Path::new(&root), &target)
}

fn main() {
    if let Err(error) = verify() {
        eprintln!("{error:#}");
        std::process::exit(1);
    }
}
