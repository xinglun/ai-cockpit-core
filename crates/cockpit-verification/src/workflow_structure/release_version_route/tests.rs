use super::*;
use crate::workflow_structure::test_fixtures::replace as mutate;

const RELEASE: &str = include_str!("../../../../../.github/workflows/release.yml");
const SOURCE_VERSION: &str = "      - name: Verify source workspace versions\n        env:\n          EXPECTED_RELEASE_SOURCE: ${{ needs.release_preflight.outputs.source_revision }}\n        run: target/release/ai-cockpit __release-source-quality-preflight workspace-versions\n";

#[test]
fn actual_release_yaml_requires_both_version_routes() {
    assert_eq!(validate_release_version_route(RELEASE), Ok(()));
    let renamed = mutate(
        RELEASE,
        "name: Verify source workspace versions",
        "name: Check Cargo versions",
    );
    let quoted = mutate(
        &renamed,
        &format!("run: {VERSIONS}"),
        &format!("run: '{VERSIONS}'"),
    );
    assert_eq!(validate_release_version_route(&quoted), Ok(()));
    let retention = mutate(
        &quoted,
        "path: ${{ runner.temp }}/post-release-version-consistency/\n          if-no-files-found: error\n          retention-days: 30",
        "path: ${{ runner.temp }}/post-release-version-consistency/\n          if-no-files-found: error\n          retention-days: 21",
    );
    assert_eq!(validate_release_version_route(&retention), Ok(()));
}

#[test]
fn deceptive_version_wiring_is_rejected() {
    let source_run = format!("run: {VERSIONS}");
    let verify_run = format!("run: '{VERIFY}'");
    let restore_run = format!("run: '{RESTORE}'");
    let dispatch = "        run: target/release/ai-cockpit __release-source-quality-preflight dispatch-quality\n";
    let after_dispatch = mutate(
        &mutate(RELEASE, SOURCE_VERSION, ""),
        dispatch,
        &format!("{dispatch}{SOURCE_VERSION}"),
    );
    let cases = [
        (
            mutate(
                RELEASE,
                "needs: [build, release_input_preflight, release_preflight, source_quality]",
                "needs: [build, release_input_preflight, release_preflight]",
            ),
            "aggregate: wrong release dependencies",
        ),
        (
            mutate(
                RELEASE,
                "needs: [release_input_preflight, release_preflight]\n    env:",
                "needs: [release_input_preflight, release_preflight, source_quality]\n    env:",
            ),
            "build: wrong release dependencies",
        ),
        (
            mutate(
                RELEASE,
                "needs: [release_input_preflight, release_preflight]\n    env:",
                "needs: [release_input_preflight]\n    env:",
            ),
            "build: wrong release dependencies",
        ),
        (
            mutate(
                RELEASE,
                "  publish:\n    if: >-\n",
                "  publish:\n    if: >-\n      always() &&\n",
            ),
            "publish: release stage condition",
        ),
        (
            mutate(
                RELEASE,
                "smoke_windows, staged_adopter_acceptance, staged_adopter_upgrade_acceptance, attest, release_input_preflight]",
                "smoke_windows, staged_adopter_acceptance, staged_adopter_upgrade_acceptance, attest, release_input_preflight]\n    continue-on-error: true",
            ),
            "publish",
        ),
        (
            mutate(
                RELEASE,
                "needs: [build, aggregate, source_quality, release_policy, verify, smoke_homebrew, smoke_linux, smoke_windows, staged_adopter_acceptance, staged_adopter_upgrade_acceptance, attest, release_input_preflight]",
                "needs: [build, aggregate, release_policy, verify, smoke_homebrew, smoke_linux, smoke_windows, staged_adopter_acceptance, staged_adopter_upgrade_acceptance, attest, release_input_preflight]",
            ),
            "publish: wrong release dependencies",
        ),
        (mutate(RELEASE, SOURCE_VERSION, ""), "workspace-versions"),
        (
            mutate(RELEASE, &source_run, &format!("run: echo '{VERSIONS}'")),
            "workspace-versions",
        ),
        (
            mutate(RELEASE, SOURCE_VERSION, &format!("      # {VERSIONS}\n")),
            "workspace-versions",
        ),
        (
            mutate(
                &mutate(RELEASE, SOURCE_VERSION, ""),
                "  adopter_acceptance:",
                &format!(
                    "  unrelated_versions:\n    steps:\n{SOURCE_VERSION}  adopter_acceptance:"
                ),
            ),
            "workspace-versions",
        ),
        (
            mutate(RELEASE, SOURCE_VERSION, &SOURCE_VERSION.repeat(2)),
            "duplicate",
        ),
        (
            mutate(
                RELEASE,
                SOURCE_VERSION,
                &SOURCE_VERSION.replace("        env:", "        if: false\n        env:"),
            ),
            "unexpected if",
        ),
        (
            mutate(
                RELEASE,
                SOURCE_VERSION,
                &SOURCE_VERSION.replace(
                    "        env:",
                    "        continue-on-error: true\n        env:",
                ),
            ),
            "unexpected continue-on-error",
        ),
        (
            mutate(
                RELEASE,
                SOURCE_VERSION,
                &SOURCE_VERSION.replace(SOURCE_ENV, "${{ github.sha }}"),
            ),
            "EXPECTED_RELEASE_SOURCE",
        ),
        (after_dispatch, "out of order"),
        (
            mutate(
                RELEASE,
                &source_run,
                &format!("working-directory: release-source\n        {source_run}"),
            ),
            "unexpected working-directory",
        ),
        (mutate(RELEASE, &verify_run, &restore_run), "duplicate"),
        (
            mutate(
                RELEASE,
                "RELEASE_TAG: ${{ github.event.inputs.to_tag || github.ref_name }}\n        run: '\"$RUNNER_TEMP/release-version-evidence-writer/release/cockpit-ci-release-close\" verify-version'",
                &format!("RELEASE_TAG: ${{{{ github.sha }}}}\n        {verify_run}"),
            ),
            "RELEASE_TAG",
        ),
        (
            mutate(
                RELEASE,
                "ref: ${{ github.workflow_sha }}\n          path: target/release-version-evidence-source",
                "ref: ${{ github.sha }}\n          path: target/release-version-evidence-source",
            ),
            "github.workflow_sha",
        ),
        (
            mutate(
                RELEASE,
                "run: cargo build --locked --release --manifest-path target/release-version-evidence-source",
                "run: cargo build --release --manifest-path target/release-version-evidence-source",
            ),
            "cargo build --locked",
        ),
        (
            mutate(
                RELEASE,
                &verify_run,
                &format!("continue-on-error: true\n        {verify_run}"),
            ),
            "unexpected continue-on-error",
        ),
    ];
    for (source, diagnostic) in cases {
        let error = validate_release_version_route(&source).expect_err(diagnostic);
        assert!(
            error.contains(diagnostic),
            "expected {diagnostic}, got {error}"
        );
    }
    assert_rerun_restore_keeps_first_release_and_first_attempt_guards();
}

fn assert_rerun_restore_keeps_first_release_and_first_attempt_guards() {
    let restore_step = concat!(
        "      - name: Restore version consistency receipt on rerun\n",
        "        if: >-\n",
        "          github.run_attempt > 1 &&\n",
        "          !(needs.release_input_preflight.outputs.plan_mode == 'source_only_release' && github.event.inputs.from_tag == '')\n",
    );
    assert_eq!(validate_release_version_route(RELEASE), Ok(()));
    for condition in [
        "github.run_attempt > 1",
        "!(needs.release_input_preflight.outputs.plan_mode == 'source_only_release' && github.event.inputs.from_tag == '')",
        "github.run_attempt > 1 && !(needs.release_input_preflight.outputs.plan_mode == 'source_only_release' && github.event.inputs.from_tag != '')",
    ] {
        let changed = mutate(
            RELEASE,
            restore_step,
            &format!(
                "      - name: Restore version consistency receipt on rerun\n        if: >-\n          {condition}\n"
            ),
        );
        let error = validate_release_version_route(&changed).unwrap_err();
        assert!(error.contains("incorrect if"), "{condition}: {error}");
    }
}
