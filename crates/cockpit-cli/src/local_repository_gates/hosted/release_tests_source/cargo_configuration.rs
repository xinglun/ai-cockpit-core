use super::{Command, Digest, Instant, Path, Result, Stdio, bounded_child, ensure};
pub(super) use crate::native_gate_execution::cargo_configuration::audit_invocation_scope;

fn source_git(root: &Path) -> Command {
    let mut command = Command::new("/usr/bin/git");
    command
        .env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .current_dir(root)
        .args(["--no-replace-objects", "--literal-pathspecs"])
        .stdin(Stdio::null());
    command
}

pub(super) fn audit_committed_source(
    root: &Path,
    revision: &str,
    deadline: Instant,
) -> Result<Option<Digest>> {
    crate::native_gate_execution::cargo_configuration::audit_committed_source(
        root,
        revision,
        |args| {
            let mut git = source_git(root);
            git.args(args);
            let observed = bounded_child(&mut git, "cargo_configuration_commit", deadline)?;
            ensure!(
                observed.stderr.is_empty(),
                "incomplete Cargo configuration source observation"
            );
            Ok(observed.stdout.into_bytes())
        },
    )
}
