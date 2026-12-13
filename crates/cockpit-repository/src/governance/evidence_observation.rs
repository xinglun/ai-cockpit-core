use std::path::Path;

#[path = "evidence_observation_rule.rs"]
mod rule;

use rule::observe_evidence_record;

const EVIDENCE_NAMESPACE: &str = ".ai/evidence/";
const MAX_OBSERVATION_BYTES: usize = 4 * 1024 * 1024;
const UNAVAILABLE: &str =
    "evidence record unavailable or outside the repository evidence namespace";

pub fn read_repository_evidence_record(
    root: &Path,
    requested: &str,
) -> Result<(String, Vec<u8>), &'static str> {
    let relative = if requested.contains('/') {
        requested.to_owned()
    } else {
        let suffix = if requested.ends_with(".json") {
            ""
        } else {
            ".json"
        };
        if !safe_component(requested) {
            return Err(UNAVAILABLE);
        }
        format!("{EVIDENCE_NAMESPACE}{requested}{suffix}")
    };
    let namespace = relative.starts_with(EVIDENCE_NAMESPACE);
    let components = relative.split('/').all(safe_component);
    if !observe_evidence_record!(namespace, components) {
        return Err(UNAVAILABLE);
    }
    let bytes = crate::registered_worktree_evidence::read_current_evidence_record(
        root,
        &relative,
        MAX_OBSERVATION_BYTES,
    )
    .map_err(|_| UNAVAILABLE)?;
    Ok((relative, bytes))
}

fn safe_component(part: &str) -> bool {
    !part.is_empty()
        && !part.ends_with('.')
        && part == part.trim()
        && !part.contains([':', '\\'])
        && !part.chars().any(char::is_control)
}
