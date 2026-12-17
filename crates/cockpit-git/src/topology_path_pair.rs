use super::*;

pub(super) fn observe_pair_before(
    deadline: Instant,
    observe: impl FnOnce() -> Result<BoundedGitOutput, GitError>,
) -> Result<BoundedGitOutput, GitError> {
    if Instant::now() >= deadline {
        return Err(GitError::CommandTimeout { timeout_ms: 0 });
    }
    observe()
}

fn canonical_pair(body: &[u8], root: &Path) -> Option<(PathBuf, PathBuf)> {
    if body.len() > SCOPED_GIT_OUTPUT_BYTES {
        return None;
    }
    let text = std::str::from_utf8(body).ok()?.strip_suffix('\n')?;
    let (git_dir, common_dir) = text.split_once('\n')?;
    if [git_dir, common_dir].iter().any(|field| {
        field.is_empty() || field.trim() != *field || field.chars().any(char::is_control)
    }) {
        return None;
    }
    Some((
        resolve_git_path(root, git_dir.trim()).ok()?,
        resolve_git_path(root, common_dir.trim()).ok()?,
    ))
}

pub(super) fn select_pair(
    capture: Result<BoundedGitOutput, GitError>,
    root: &Path,
    time_remaining: impl Fn() -> bool,
    legacy: impl FnOnce() -> Result<(PathBuf, PathBuf), GitError>,
) -> Result<(PathBuf, PathBuf), GitError> {
    use super::topology_path_pair_rule::topology_path_pair_route;
    let known_exit = capture
        .as_ref()
        .is_ok_and(|output| output.exit_code.is_some());
    let pair = capture.as_ref().ok().and_then(|output| {
        if output.success && output.exit_code == Some(0) && time_remaining() {
            canonical_pair(&output.stdout, root)
        } else {
            None
        }
    });
    match topology_path_pair_route!(
        capture.is_ok(),
        known_exit,
        time_remaining(),
        pair.is_some()
    ) {
        1 => pair.ok_or_else(|| GitError::InvalidTopology(root.to_owned())),
        2 => legacy(),
        _ => match capture {
            Err(error) => Err(error),
            Ok(output) if output.exit_code.is_none() => Err(command_error(&output.stderr)),
            Ok(_) => Err(GitError::CommandTimeout { timeout_ms: 0 }),
        },
    }
}

#[cfg(test)]
std::thread_local! {
    static TEST_QUERIES: std::cell::RefCell<Option<Vec<&'static str>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) fn note_test_query(name: &'static str) {
    TEST_QUERIES.with_borrow_mut(|queries| {
        if let Some(queries) = queries {
            queries.push(name);
        }
    });
}

#[cfg(test)]
mod tests;
