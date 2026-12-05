use super::{contains, first_job_body, workflow_lines};

#[derive(Clone, Copy)]
pub(super) enum RequiredText {
    Substring(&'static str),
    LinePrefix(&'static str),
    WholeLine(&'static str),
}

impl RequiredText {
    fn is_present(self, workflow: &[u8]) -> bool {
        match self {
            Self::Substring(needle) => contains(workflow, needle),
            Self::LinePrefix(prefix) => {
                workflow_lines(workflow).any(|line| line.starts_with(prefix.as_bytes()))
            }
            Self::WholeLine(expected) => {
                workflow_lines(workflow).any(|line| line == expected.as_bytes())
            }
        }
    }
}

pub(super) struct Requirement(pub(super) RequiredText, pub(super) &'static str);

pub(super) fn first_missing(workflow: &[u8], requirements: &[Requirement]) -> Option<String> {
    requirements
        .iter()
        .find(|Requirement(text, _)| !text.is_present(workflow))
        .map(|Requirement(_, message)| (*message).to_owned())
}

pub(super) fn recovery_failure(workflow: &[u8]) -> Option<String> {
    if !first_job_body(workflow, b"  adopter_acceptance:")
        .any(|line| contains(line, r#"cockpit-ci-verify-release-helper" public-install"#))
    {
        return Some("post-release job must invoke the adopter acceptance harness".to_owned());
    }
    first_missing(workflow, ACCEPTANCE_RECOVERY)
}

pub(super) fn manual_failure(workflow: &[u8]) -> Option<String> {
    first_missing(workflow, MANUAL_ACCEPTANCE)
}

use RequiredText::{LinePrefix, Substring, WholeLine};

const ACCEPTANCE_RECOVERY: &[Requirement] = &[
    Requirement(
        Substring("--candidate-dir"),
        "staged adopter acceptance must consume the candidate artifact",
    ),
    Requirement(
        Substring("--to-candidate-dir"),
        "staged N-1 acceptance must consume the candidate artifact",
    ),
    Requirement(
        Substring(
            "needs: [publish_handoff, release_tools, post_release_helper, release_input_preflight]",
        ),
        "adopter acceptance must run after publication handoff, mode-specific tooling, and typed preflight",
    ),
    Requirement(
        Substring(
            "needs: [publish, publish_handoff, release_tools, post_release_helper, release_input_preflight]",
        ),
        "N-1 acceptance must run after publication, mode-specific handoff, and typed preflight",
    ),
    Requirement(
        Substring("Fail when the close receipt is not passed"),
        "close must fail when its persisted receipt is not passed",
    ),
    Requirement(
        Substring(".state == \"passed\""),
        "close must distinguish a passed receipt from a green summary step",
    ),
    Requirement(
        LinePrefix("      post_release_acceptance:"),
        "post-release-only recovery input is required",
    ),
    Requirement(
        Substring("INPUT_POST_RELEASE_ACCEPTANCE"),
        "post-release-only mode must reach the input resolver",
    ),
    Requirement(
        Substring("INPUT_REUSE_RUN_ID"),
        "post-release-only mode must expose an explicit reusable-run identity",
    ),
    Requirement(
        Substring("--bin cockpit-ci-verify-release-helper -- resolve-release-plan"),
        "resolver must receive the explicit post-release mode",
    ),
    Requirement(
        Substring("REUSE_RUN_ID: ${{ github.event.inputs.reuse_run_id }}"),
        "resolver must receive the reusable-run identity",
    ),
    Requirement(
        LinePrefix("  post_release_helper:"),
        "post-release-only mode must restore a prebuilt helper in a separate job",
    ),
    Requirement(
        Substring("-- restore-post-release"),
        "post-release-only mode must reuse the requested prior run artifact",
    ),
    Requirement(
        Substring("recover-public-handoff"),
        "post-release-only mode must verify public Release identity and assets",
    ),
    Requirement(
        Substring("Preflight helper handoff protocol compatibility"),
        "reused helper protocol must be checked before public acceptance",
    ),
    Requirement(
        Substring("plan_mode == 'post_release_acceptance'"),
        "post-release-only mode must be explicit in job conditions",
    ),
    Requirement(
        Substring("plan_mode != 'post_release_acceptance'"),
        "expensive publication jobs must be excluded from post-release-only mode",
    ),
    Requirement(
        Substring("needs: [publish, release_input_preflight]"),
        "public version consistency must support a post-release path without publication",
    ),
    Requirement(
        Substring(
            "needs: [publish_handoff, release_tools, post_release_helper, release_input_preflight]",
        ),
        "public install must select the helper for its execution mode",
    ),
    Requirement(
        Substring(
            "needs: [publish, publish_handoff, release_tools, post_release_helper, release_input_preflight]",
        ),
        "public upgrade must select the helper for its execution mode",
    ),
    Requirement(
        Substring("needs.post_release_helper.result"),
        "post-release acceptance must gate on helper restoration",
    ),
    Requirement(
        Substring("post-release-only recovery"),
        "workflow must document the non-publishing recovery boundary",
    ),
];

const MANUAL_ACCEPTANCE: &[Requirement] = &[
    Requirement(
        Substring("if: always()"),
        "adopter acceptance evidence must upload after success or failure",
    ),
    Requirement(
        Substring(r#"cockpit-ci-verify-release-helper" public-upgrade"#),
        "N-1 post-release job must invoke the public-artifact upgrade harness",
    ),
    Requirement(
        Substring("INPUT_FROM_TAG"),
        "manual N-1 acceptance must receive an explicit from tag",
    ),
    Requirement(
        Substring("INPUT_TO_TAG"),
        "manual N-1 acceptance must receive an explicit to tag",
    ),
    Requirement(
        Substring("HANDOFF_RUN_ID"),
        "manual public acceptance must consume a handoff from a completed publication run",
    ),
    Requirement(
        Substring("restore-selected-handoff"),
        "manual public acceptance must download the immutable publication handoff",
    ),
    Requirement(
        Substring("INPUT_CONTRACT_PATH: ${{ github.event.inputs.contract_path }}"),
        "optional Contract input must not be passed to the resolver when empty",
    ),
    Requirement(
        Substring("INPUT_HANDOFF_RUN_ID: ${{ github.event.inputs.handoff_run_id }}"),
        "optional handoff input must not be passed to the resolver when empty",
    ),
    Requirement(
        Substring("steps.release_pair.outputs.from_tag"),
        "N-1 execution must use the resolved immutable Release pair",
    ),
    Requirement(
        Substring(r#"cockpit-ci-verify-release-helper" record-public-no-predecessor"#),
        "first-release N-1 boundary must be explicit",
    ),
    Requirement(
        Substring("release-adopter-upgrade-"),
        "N-1 evidence must be uploaded independently",
    ),
    Requirement(
        Substring("release close recorded failure; dependent acceptance was not executed"),
        "release close must record dependency failure without becoming a second failure",
    ),
    Requirement(
        Substring("Fail when the close receipt is not passed"),
        "release close must fail when its persisted receipt is not passed",
    ),
    Requirement(
        Substring(
            "needs: [publish_handoff, post_release_version_consistency, adopter_acceptance, adopter_upgrade_acceptance, release_input_preflight]",
        ),
        "release close must wait for public acceptance, consistency receipts, and typed preflight",
    ),
    Requirement(
        WholeLine("    needs: [publish, release_input_preflight]"),
        "public version consistency must run in parallel with post-release acceptance",
    ),
    Requirement(
        Substring("-- recheck-provider-identity"),
        "publish must compare the peeled tag commit",
    ),
    Requirement(
        Substring("--bin cockpit-ci-stage-release-source -- prepare"),
        "source quality must restore executable permissions after artifact download",
    ),
];
#[cfg(test)]
mod tests {
    use super::{LinePrefix, Requirement, Substring, WholeLine, first_missing};

    #[test]
    fn prefix_and_whole_line_keep_distinct_anchoring() {
        let prefix = LinePrefix("  post_release_helper:");
        assert!(prefix.is_present(b"jobs:\n  post_release_helper: trailing"));
        assert!(!prefix.is_present(b"jobs:\n    post_release_helper:"));
        let whole = WholeLine("    needs: [publish, release_input_preflight]");
        assert!(whole.is_present(b"    needs: [publish, release_input_preflight]\nnext:"));
        assert!(!whole.is_present(b"    needs: [publish, release_input_preflight] "));
        assert!(!whole.is_present(b"      needs: [publish, release_input_preflight]"));
    }

    #[test]
    fn the_first_missing_requirement_wins_in_policy_order() {
        let requirements = [
            Requirement(WholeLine("  start"), "start step"),
            Requirement(Substring("second"), "second step"),
            Requirement(LinePrefix("  third"), "third step"),
        ];
        assert_eq!(
            first_missing(b"  third\n  start\n", &requirements).as_deref(),
            Some("second step"),
        );
        assert_eq!(
            first_missing(b"  third\n", &requirements).as_deref(),
            Some("start step"),
        );
        assert_eq!(
            first_missing(b"  third\n  start\nsecond\n", &requirements),
            None
        );
    }
}
