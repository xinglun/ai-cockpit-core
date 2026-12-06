use super::{contains, job_sections};

#[derive(Clone, Copy)]
struct Job<'a> {
    workflow: &'a [u8],
    name: &'static str,
}

impl<'a> Job<'a> {
    fn lines(self) -> impl Iterator<Item = &'a [u8]> {
        job_sections(self.workflow, self.name.as_bytes())
    }

    fn has(self, marker: &str) -> bool {
        self.lines().any(|line| contains(line, marker))
    }

    fn first_missing<'b>(self, markers: &'b [&str]) -> Option<&'b str> {
        markers.iter().copied().find(|marker| !self.has(marker))
    }

    fn require(self, rules: &[(&str, &str)]) -> Option<String> {
        rules
            .iter()
            .find(|(marker, _)| !self.has(marker))
            .map(|(_, failure)| (*failure).to_owned())
    }
}

fn job<'a>(workflow: &'a [u8], name: &'static str) -> Job<'a> {
    Job { workflow, name }
}

pub(super) fn staging_failure(workflow: &[u8]) -> Option<String> {
    let source_quality = job(workflow, "source_quality");
    if let Some(marker) = source_quality.first_missing(&[
        "--bin cockpit-ci-stage-release-source -- prepare",
        "--bin cockpit-ci-stage-release-source -- stage-tools",
    ]) {
        return Some(format!(
            "source_quality must stage the typed Runtime at the canonical source-local path; missing {marker}"
        ));
    }

    let aggregate = job(workflow, "aggregate");
    if let Some(marker) = aggregate.first_missing(&[
        "HEAD_REVISION: ${{ needs.release_input_preflight.outputs.head_revision }}",
        "RELEASE_SOURCE_REVISION: ${{ needs.release_input_preflight.outputs.release_source_revision }}",
        "tools/cockpit-release ci-aggregate --dist dist",
    ]) {
        return Some(format!(
            "aggregate must preserve the workflow head and bind the normal release manifest to the typed source revision; missing {marker}"
        ));
    }

    uses_execution_head_for_product(aggregate).then(|| {
        "normal release manifest must not use the workflow execution head as its product source commit".to_owned()
    })
}

fn uses_execution_head_for_product(aggregate: Job<'_>) -> bool {
    let branch_marker = r#"elif [[ "$PLAN_MODE" == normal_release ]]; then"#;
    aggregate
        .lines()
        .skip_while(|line| !contains(line, branch_marker))
        .filter(|line| !contains(line, branch_marker))
        .take_while(|line| *line != b"          else")
        .any(|line| contains(line, r#"commit="$GITHUB_SHA""#))
}

const RECOVERY_SOURCE: &str = "ref: ${{ ((needs.release_input_preflight.outputs.plan_mode == 'normal_release' || needs.release_input_preflight.outputs.plan_mode == 'source_only_release' || needs.release_input_preflight.outputs.plan_mode == 'historical_tag_recovery' || needs.release_input_preflight.outputs.plan_mode == 'post_release_acceptance') && github.event.inputs.to_tag) || github.ref }}";
const EXECUTION_SOURCE: &str = "ref: ${{ github.sha }}";
const PUBLIC_SOURCE: &str = "ref: ${{ (github.event_name == 'workflow_dispatch' && github.event.inputs.to_tag) || github.ref }}";
const ACCEPTANCE_JOBS: [&str; 4] = [
    "staged_adopter_acceptance",
    "staged_adopter_upgrade_acceptance",
    "adopter_acceptance",
    "adopter_upgrade_acceptance",
];

pub(super) fn source_and_retry_failure(workflow: &[u8]) -> Option<String> {
    if let Some(source) = ["build", "aggregate"]
        .into_iter()
        .find(|name| !job(workflow, name).has(RECOVERY_SOURCE))
    {
        return Some(format!(
            "{source} must bind build inputs to the requested immutable tag source"
        ));
    }

    if let Some(failure) = job(workflow, "source_quality")
        .require(&[
            ("path: release-source", "source_quality must checkout the immutable release source separately"),
            ("__release-source-quality-preflight contract-gate", "source_quality must run Contract verification against the immutable release source"),
            ("needs.release_preflight.outputs.source_revision", "source_quality must bind its checkout to the preflight source identity"),
        ])
        .or_else(|| {
            job(workflow, "release_preflight").require(&[
                ("__release-source-quality-preflight plan-route", "release preflight route planning must use the immutable source revision"),
            ])
        })
    {
        return Some(failure);
    }

    for (name, source_argument) in ACCEPTANCE_JOBS.into_iter().zip([
        r#"--source-repo "$GITHUB_WORKSPACE/release-source""#,
        r#"--source-repo "$GITHUB_WORKSPACE/release-source""#,
        r#"cockpit-ci-verify-release-helper" public-install"#,
        r#"cockpit-ci-verify-release-helper" public-upgrade"#,
    ]) {
        if let Some(failure) = job(workflow, name).require(&[
            (
                EXECUTION_SOURCE,
                "must execute orchestration from github.sha",
            ),
            (
                PUBLIC_SOURCE,
                "must bind source identity to the requested immutable Release tag",
            ),
            (
                "path: release-source",
                "must checkout immutable release source separately",
            ),
            (
                source_argument,
                "must pass the separate immutable source checkout",
            ),
        ]) {
            return Some(format!("{name} {failure}"));
        }
    }

    for name in [ACCEPTANCE_JOBS[0], ACCEPTANCE_JOBS[1]] {
        if let Some(failure) = retry_failure(job(workflow, name)) {
            return Some(format!("{name} {failure}"));
        }
    }

    let upgrade = job(workflow, ACCEPTANCE_JOBS[1]);
    let pair = upgrade
        .lines()
        .position(|line| contains(line, "name: Resolve public N-1 and staged candidate pair"));
    let restore = upgrade
        .lines()
        .position(|line| contains(line, "name: Restore the exact staged N-1 artifact on rerun"));
    (!matches!((pair, restore), (Some(pair), Some(restore)) if pair < restore)).then(|| {
        "N-1 tags must resolve before exact-attempt artifact identity validation".to_owned()
    })
}

fn retry_failure(retry: Job<'_>) -> Option<String> {
    retry
        .require(&[
            ("actions: read", "must have read-only Actions access to inspect the exact prior attempt and artifacts"),
            ("id: restore_attempt", "must expose the typed resume decision from its exact-attempt restore step"),
            ("staged-attempt-artifact restore", "must use the shared fail-closed staged artifact restorer"),
            ("RELEASE_PLAN_DIGEST: ${{ needs.release_input_preflight.outputs.plan_digest }}", "must bind retries to the current typed ReleasePlan digest"),
            ("RELEASE_SOURCE_REVISION: ${{ needs.release_input_preflight.outputs.release_source_revision }}", "must bind retries to the current immutable release source"),
            ("RESUME_ACCEPTANCE: ${{ steps.restore_attempt.outputs.resume }}", "must derive --resume from verified artifact restoration, not from attempt number"),
            ("run-staged-acceptance", "must use the native staged acceptance resume decision"),
            ("staged-attempt-artifact seal", "must upload a checksummed identity binding for later exact-attempt recovery"),
        ])
        .or_else(|| {
            retry
                .has(r#"gh run download "$GITHUB_RUN_ID""#)
                .then(|| "must not bypass exact artifact enumeration with a name-only download".to_owned())
        })
}

#[cfg(test)]
mod tests {
    use super::{job, retry_failure, uses_execution_head_for_product};

    #[test]
    fn only_matching_job_headers_and_bodies_feed_static_rules() {
        let workflow = b"  wanted: header marker\n    first body marker\n  nearby-job:\n    unrelated marker\n  wanted:\n    last body marker\n";
        let wanted = job(workflow, "wanted");
        assert!(wanted.has("header marker"));
        assert!(wanted.has("first body marker"));
        assert!(wanted.has("last body marker"));
        assert!(!wanted.has("unrelated marker"));
        assert_eq!(
            wanted.first_missing(&["last body marker", "missing one", "missing two"]),
            Some("missing one"),
        );
    }

    #[test]
    fn aggregate_only_rejects_the_workflow_head_inside_the_normal_release_branch() {
        let forbidden = br#"  aggregate:
          elif [[ "$PLAN_MODE" == normal_release ]]; then
            commit="$GITHUB_SHA"
          else
            commit="$release_source_revision"
"#;
        assert!(uses_execution_head_for_product(job(forbidden, "aggregate")));
        let allowed = br#"  aggregate:
          elif [[ "$PLAN_MODE" == normal_release ]]; then
            commit="$release_source_revision"
          else
            commit="$GITHUB_SHA"
"#;
        assert!(!uses_execution_head_for_product(job(allowed, "aggregate")));
    }

    #[test]
    fn retry_reports_required_facts_before_the_forbidden_download() {
        let workflow = br#"  staged_adopter_acceptance:
    run: gh run download "$GITHUB_RUN_ID"
  another:
    actions: read
"#;
        assert_eq!(
            retry_failure(job(workflow, "staged_adopter_acceptance")).as_deref(),
            Some(
                "must have read-only Actions access to inspect the exact prior attempt and artifacts"
            ),
        );
    }
}
