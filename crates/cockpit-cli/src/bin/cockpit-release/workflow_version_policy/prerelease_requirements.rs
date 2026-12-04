use super::acceptance_requirements::{
    RequiredText::{LinePrefix, Substring, WholeLine},
    Requirement,
};

pub(super) const BUILD_PREREQUISITES: &[Requirement] = &[
    Requirement(
        Substring("cockpit-release"),
        "canonical release tooling must run in the workflow",
    ),
    Requirement(
        LinePrefix("  release_tools:"),
        "shared release acceptance tooling must be built once",
    ),
    Requirement(
        WholeLine("    needs: [release_input_preflight, release_preflight, source_quality]"),
        "expensive release helper compilation must wait for typed preflight and source quality",
    ),
    Requirement(
        WholeLine(
            "    needs: [release_input_preflight, release_preflight, source_quality, release_tools]",
        ),
        "build must wait for typed preflight, source quality, and release_tools before expensive compilation",
    ),
    Requirement(
        Substring("cockpit-release-tool-ubuntu-x86_64"),
        "Linux release jobs must consume the prebuilt release helper",
    ),
];

pub(super) const BUILD_OUTPUT: &[Requirement] = &[
    Requirement(
        Substring("COCKPIT_RELEASE_BIN"),
        "adopter acceptance must use the identity-bound resume helper",
    ),
    Requirement(
        Substring("ai-cockpit-publish-handoff"),
        "public acceptance must consume the post-publication handoff artifact",
    ),
    Requirement(
        Substring(r#"cockpit-ci-verify-release-helper" public-install"#),
        "public acceptance must bind the publication handoff",
    ),
    Requirement(
        Substring("release-manifest.json"),
        "canonical manifest must be emitted",
    ),
    Requirement(
        Substring("SHA256SUMS"),
        "canonical checksum set must be emitted",
    ),
    Requirement(
        LinePrefix("  release_input_preflight:"),
        "cheap identity preflight must run before Runtime compilation",
    ),
    Requirement(
        Substring("name: Validate cheap release input and resource identity"),
        "cheap release input and resource checks must be explicit",
    ),
    Requirement(
        Substring("--manifest-path tests/ci/repository-prechecks/Cargo.toml -- release-input"),
        "manual release dispatch must reject missing required tags before compilation",
    ),
];

pub(super) const PREFLIGHT_INPUTS: &[Requirement] = &[
    Requirement(
        Substring("work_item_id:"),
        "recovery must expose an explicit Work Item identity input",
    ),
    Requirement(
        Substring("contract_path:"),
        "recovery must accept an explicit Contract path",
    ),
    Requirement(
        Substring("source_work_item_id:"),
        "recovery must expose a separate source-verification Work Item identity input",
    ),
    Requirement(
        Substring("source_contract_path:"),
        "recovery must accept a separate source-verification Contract path",
    ),
    Requirement(
        Substring("--bin cockpit-ci-verify-release-helper -- resolve-release-plan"),
        "release routing must use the typed ReleasePlan adapter",
    ),
];

pub(super) const PREFLIGHT_REPORT: &[Requirement] = &[
    Requirement(
        Substring("planDigest"),
        "release routing must persist the canonical plan digest",
    ),
    Requirement(
        Substring("name: Upload release input preflight evidence"),
        "identity failures must persist a structured preflight result",
    ),
];

pub(super) const LIFECYCLE_HANDOFF: &[Requirement] = &[
    Requirement(
        Substring("release-lifecycle-handoff"),
        "release must persist an identity-bound lifecycle handoff",
    ),
    Requirement(
        Substring(".runtimeIdentity.digest"),
        "lifecycle handoff must bind the exact candidate Runtime digest",
    ),
    Requirement(
        Substring("close-inputs/preflight"),
        "release close must consume the preflight lifecycle handoff",
    ),
    Requirement(
        Substring("governance_binding_failed"),
        "release close must fail closed on a missing or mismatched governance binding",
    ),
];

pub(super) const PACKAGED_ARTIFACTS: &[Requirement] = &[
    Requirement(
        Substring("dist/ai-cockpit-v*-*.spdx.json"),
        "publication and attestation must select only target-bound SBOM filenames",
    ),
    Requirement(
        Substring("tools/cockpit-release run-homebrew-smoke --dist dist"),
        "Homebrew install, fixture test and version smoke must use the release helper",
    ),
];

pub(super) const PRERELEASE_JOBS: &[Requirement] = &[
    Requirement(LinePrefix("  publish:"), "publish job must be present"),
    Requirement(
        Substring("needs:"),
        "publish must depend on verification jobs",
    ),
    Requirement(
        LinePrefix("  release_preflight:"),
        "cheap release preflight must run before build and expensive verification",
    ),
    Requirement(
        LinePrefix("  source_quality:"),
        "source-quality job must be present",
    ),
    Requirement(
        Substring("source_revision: ${{ steps.bind_source_identity.outputs.source_revision }}"),
        "release preflight must export the immutable source revision to source quality",
    ),
    Requirement(
        LinePrefix("  release_policy:"),
        "release-policy job must be present",
    ),
    Requirement(
        LinePrefix("  attest:"),
        "final attestation job must be present",
    ),
    Requirement(
        LinePrefix("  publish_handoff:"),
        "post-publication handoff job must be present",
    ),
    Requirement(
        LinePrefix("  post_release_version_consistency:"),
        "post-publication version consistency job must be present",
    ),
    Requirement(
        LinePrefix("  adopter_acceptance:"),
        "post-release adopter acceptance job must be present",
    ),
    Requirement(
        LinePrefix("  adopter_upgrade_acceptance:"),
        "post-release N-1 upgrade acceptance job must be present",
    ),
    Requirement(
        LinePrefix("  release_close:"),
        "release close barrier job must be present",
    ),
    Requirement(
        Substring("PUBLISH_EXISTING_TAG: 'false'"),
        "retired historical recovery must remain disabled at workflow input",
    ),
    Requirement(
        LinePrefix("      publish_candidate:"),
        "normal publication must have an explicit workflow input",
    ),
    Requirement(
        Substring("plan_mode == 'normal_release'"),
        "normal publication must be explicitly enabled by the resolved plan",
    ),
];

pub(super) const STAGED_SOURCE_PLAN: &[Requirement] = &[
    Requirement(
        LinePrefix("  staged_adopter_acceptance:"),
        "pre-publication staged adopter acceptance job must be present",
    ),
    Requirement(
        LinePrefix("  staged_adopter_upgrade_acceptance:"),
        "pre-publication staged N-1 acceptance job must be present",
    ),
    Requirement(
        Substring(r#"exec "$source_runner" __repository-gate-execute --hosted-session"#),
        "source quality must run the canonical repository gate manifest",
    ),
    Requirement(
        Substring("__release-source-quality-preflight plan-route"),
        "release preflight must derive the typed repository route in Rust",
    ),
];

pub(super) const SOURCE_QUALITY_ROUTE: &[Requirement] = &[
    Requirement(
        Substring("__release-source-quality-preflight enforce-source-policy"),
        "source quality must use the release route floor",
    ),
    Requirement(
        Substring("__release-source-quality-preflight plan-route"),
        "source quality must require the strict route",
    ),
    Requirement(
        Substring("--route-receipt"),
        "source quality must consume the typed route receipt",
    ),
    Requirement(
        Substring("steps.bind_source_identity.outputs.source_base_revision"),
        "release route must use the source-verification baseline when explicitly bound",
    ),
    Requirement(
        Substring("steps.bind_source_identity.outputs.source_contract_path"),
        "release route must use the source-verification Contract when explicitly bound",
    ),
];

pub(super) const RELEASE_SOURCE_IDENTITY: &[Requirement] = &[
    Requirement(
        Substring("--bin cockpit-ci-verify-release-helper -- provider-identity-policy"),
        "release identity must bind Cargo.lock",
    ),
    Requirement(
        Substring("--manifest-path tests/ci/repository-prechecks/Cargo.toml -- release-input"),
        "publication must validate the annotated immutable tag before compilation",
    ),
    Requirement(
        Substring("--bin cockpit-ci-verify-release-helper -- recheck-provider-identity"),
        "release identity must remain bound to the remote tag commit",
    ),
    Requirement(
        Substring("plan_mode == 'close_only'"),
        "release close expression must consume the resolved plan mode",
    ),
];
