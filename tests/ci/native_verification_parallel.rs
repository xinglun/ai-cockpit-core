use serde_json::Value;

#[path = "verification_parallel_targets.rs"]
mod targets;
pub(crate) use targets::RELEASE_PARALLEL_TARGETS;

pub(crate) fn matches_parallel_release_host(
    role: &str,
    mode: &str,
    selection: &Value,
    requested: &str,
    observed: &str,
    workflow: (&str, &str, &str),
) -> bool {
    let (caller, repository, reference) = workflow;
    role == "release-parallel"
        && mode == "release_tests"
        && selection == "all-native"
        && requested == observed
        && RELEASE_PARALLEL_TARGETS
            .iter()
            .any(|(_, target)| *target == observed)
        && caller
            == format!(
                "{repository}/.github/workflows/verification-release-components.yml@{reference}"
            )
}
