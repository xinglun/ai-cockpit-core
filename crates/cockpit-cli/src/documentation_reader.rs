use std::path::{Path, PathBuf};

pub(crate) fn run(mut arguments: impl Iterator<Item = std::ffi::OsString>) -> i32 {
    let root = match (arguments.next(), arguments.next()) {
        (Some(option), Some(root)) if option == "--repo" => PathBuf::from(root),
        _ => {
            eprintln!("usage: __documentation-reader --repo <REPO> [--source-only]");
            return 2;
        }
    };
    match (arguments.next(), arguments.next()) {
        (Some(option), None) if option == "--source-only" => {
            return i32::from(
                !cockpit_verification::documentation_reader::source_only_terminal_records_unavailable(&root),
            );
        }
        (None, None) => {}
        _ => {
            eprintln!("usage: __documentation-reader --repo <REPO> [--source-only]");
            return 2;
        }
    }
    match check(&root) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error:#}");
            1
        }
    }
}

pub(crate) fn check(root: &Path) -> anyhow::Result<()> {
    cockpit_verification::documentation_reader::check(
        root,
        cockpit_verification::documentation_reader::ReaderMode::Runtime,
    )?;
    Ok(())
}
