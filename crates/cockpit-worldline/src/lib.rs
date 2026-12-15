mod git;
#[cfg(unix)]
mod isolation;
mod model;
mod rule;
mod state;

#[cfg(unix)]
pub use isolation::DockerIsolation;
pub use model::{Decision, EffectBinding, OfflinePlan, Phase, WorldlineError};
pub use state::OfflineWorldline;

/// Observe only the dedicated local ref with Git environment redirection removed.
pub fn observe_dedicated_ref(
    repository: &std::path::Path,
    target: &str,
) -> Result<String, WorldlineError> {
    if !target.starts_with("refs/worldline/offline/") {
        return Err(WorldlineError::InvalidPlan(
            "only a dedicated offline ref is observable",
        ));
    }
    git::ref_oid(repository, target)
}
