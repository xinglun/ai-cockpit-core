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

fn paired_path_fields(body: &[u8]) -> Option<(&str, &str)> {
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
    Some((git_dir, common_dir))
}

fn canonical_pair(body: &[u8], root: &Path) -> Option<(PathBuf, PathBuf)> {
    let (git_dir, common_dir) = paired_path_fields(body)?;
    canonical_pair_fields(root, git_dir, common_dir)
}

fn canonical_pair_fields(
    root: &Path,
    git_dir: &str,
    common_dir: &str,
) -> Option<(PathBuf, PathBuf)> {
    Some((
        resolve_git_path(root, git_dir.trim()).ok()?,
        resolve_git_path(root, common_dir.trim()).ok()?,
    ))
}

pub(super) fn rooted_query_may_use_native_environment(
    mut is_set: impl FnMut(&str) -> bool,
) -> bool {
    ![
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_IMPLICIT_WORK_TREE",
        "GIT_CEILING_DIRECTORIES",
        "GIT_DISCOVERY_ACROSS_FILESYSTEM",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_PARAMETERS",
    ]
    .into_iter()
    .any(&mut is_set)
}

pub(super) fn select_pair(
    capture: Result<BoundedGitOutput, GitError>,
    root: &Path,
    time_remaining: impl Fn() -> bool,
    legacy: impl FnOnce() -> Result<(PathBuf, PathBuf), GitError>,
) -> Result<(PathBuf, PathBuf), GitError> {
    select_captured_paths(
        capture,
        root,
        time_remaining,
        |output| canonical_pair(&output.stdout, root).map(Ok),
        legacy,
    )
}

pub(super) fn select_rooted_pair(
    capture: Result<BoundedGitOutput, GitError>,
    root: &Path,
    time_remaining: impl Fn() -> bool,
) -> Result<Option<(PathBuf, PathBuf)>, GitError> {
    select_captured_paths(
        capture,
        root,
        time_remaining,
        |output| {
            if output.stdout.len() > SCOPED_GIT_OUTPUT_BYTES {
                return None;
            }
            let body = std::str::from_utf8(&output.stdout).ok()?;
            let (reported_root, paths) = body.split_once('\n')?;
            if reported_root.is_empty()
                || reported_root.trim() != reported_root
                || reported_root.chars().any(char::is_control)
                || !Path::new(reported_root).is_absolute()
            {
                return None;
            }
            let (git_dir, common_dir) = paired_path_fields(paths.as_bytes())?;
            if reported_root.as_bytes() != root.to_str()?.as_bytes() {
                return Some(Err(GitError::InvalidTopology(root.to_owned())));
            }
            if !output.stderr.is_empty() {
                return None;
            }
            let pair = canonical_pair_fields(root, git_dir, common_dir)?;
            (pair.0.is_dir() && pair.1.is_dir()).then_some(Ok(Some(pair)))
        },
        || Ok(None),
    )
}

fn select_captured_paths<T>(
    capture: Result<BoundedGitOutput, GitError>,
    root: &Path,
    time_remaining: impl Fn() -> bool,
    complete_paths: impl FnOnce(&BoundedGitOutput) -> Option<Result<T, GitError>>,
    legacy: impl FnOnce() -> Result<T, GitError>,
) -> Result<T, GitError> {
    use super::topology_path_pair_rule::topology_path_pair_route;
    let known_exit = capture
        .as_ref()
        .is_ok_and(|output| output.exit_code.is_some());
    let pair = capture.as_ref().ok().and_then(|output| {
        if output.success && output.exit_code == Some(0) && time_remaining() {
            complete_paths(output)
        } else {
            None
        }
    });
    match topology_path_pair_route!(
        capture.is_ok(),
        known_exit,
        time_remaining(),
        pair.as_ref().is_some_and(Result::is_ok),
        pair.as_ref().is_some_and(Result::is_err)
    ) {
        1 | 3 => pair.unwrap_or_else(|| Err(GitError::InvalidTopology(root.to_owned()))),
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
