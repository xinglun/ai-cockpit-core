use anyhow::{Context, Result, ensure};
use clap::Parser;
pub(super) use cockpit_repository::pending_parity::{Entry, REGISTRY};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

pub const COMMAND: &str = "__pending-parity-registry-schema";

#[derive(Parser)]
#[command(name = COMMAND)]
struct Options {
    #[arg(long)]
    repo: PathBuf,
}

pub fn run(arguments: impl IntoIterator<Item = OsString>) -> i32 {
    let options =
        match Options::try_parse_from(std::iter::once(OsString::from(COMMAND)).chain(arguments)) {
            Ok(options) => options,
            Err(error) => {
                let code = error.exit_code();
                let _ = error.print();
                return code;
            }
        };
    if let Err(error) = validate(&options.repo) {
        let code = if error.is::<crate::pending_parity_registry_history::StaleRegistration>() {
            "stale_pending_parity_registration"
        } else if error.is::<RegistryEntryError>() {
            "invalid_pending_parity_registration"
        } else {
            "invalid_pending_parity_registry"
        };
        eprintln!("{code}: {REGISTRY}: {error:#}");
        return 1;
    }
    println!("pending parity registry local check passed");
    0
}

#[derive(Debug)]
struct RegistryEntryError(String);

impl std::fmt::Display for RegistryEntryError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "work item {}", self.0)
    }
}

impl std::error::Error for RegistryEntryError {}

fn validate(repo: &Path) -> Result<()> {
    let repo = repo
        .canonicalize()
        .context("resolve repository directory")?;
    ensure!(repo.is_dir(), "repository path must be a directory");
    let entries =
        cockpit_repository::pending_parity::read_registry(&repo).map_err(anyhow::Error::msg)?;
    if entries.is_empty() {
        return Ok(());
    }
    let cycle = crate::pending_parity_registry_lifecycle::ReleaseCycle::read(&repo)
        .context("resolve archived work item release cycle")?;
    for entry in entries {
        let result = crate::pending_parity_registry_binding::validate(&repo, &entry, &cycle)
            .and_then(|pr| crate::pending_parity_registry_history::validate(&repo, &entry, &pr));
        if let Err(error) = result {
            if error.is::<crate::pending_parity_registry_history::StaleRegistration>() {
                return Err(error).with_context(|| format!("work item {}", entry.work_item_id));
            }
            return Err(error).context(RegistryEntryError(entry.work_item_id));
        }
    }
    Ok(())
}
