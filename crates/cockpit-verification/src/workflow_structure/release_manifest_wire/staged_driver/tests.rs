use super::super::validate_release_manifest_wiring;
use crate::workflow_structure::test_fixtures::{for_each_line_ending, replace, replace_between};

const RELEASE: &str = include_str!("../../../../../../.github/workflows/release.yml");

#[test]
fn staged_acceptance_shares_one_pinned_driver_without_allowing_transport_or_execution_bypasses() {
    assert_eq!(validate_release_manifest_wiring(RELEASE), Ok(()));
    let aggregate = "      - name: Aggregate and bind the candidate\n";
    for (before, after) in [
        (
            aggregate,
            "      - run: cargo build --bin cockpit-ci-verify-release-helper\n      - name: Aggregate and bind the candidate\n",
        ),
        (
            "    needs: [build, release_input_preflight, release_preflight, source_quality]",
            "    needs: [build, release_input_preflight, source_quality]",
        ),
        (
            aggregate,
            "      - name: Aggregate and bind the candidate\n        if: false\n",
        ),
    ] {
        let error = validate_release_manifest_wiring(&replace(RELEASE, before, after)).unwrap_err();
        assert!(error.contains("aggregate"), "{error}");
    }
    for (before, after, job) in [
        (
            "  staged_adopter_acceptance:\n",
            "  staged_adopter_acceptance:\n    continue-on-error: true\n",
            "staged_adopter_acceptance",
        ),
        (
            "path: target/release-preflight-driver-source\n",
            "path: target/release-preflight-driver-source\n          repository: other/repo\n",
            "release_preflight",
        ),
        (
            "      staged_driver_sha256: ${{ steps.seal_staged_driver.outputs.sha256 }}",
            "      staged_driver_sha256: ${{ steps.upload_staged_driver.outputs.artifact-id }}",
            "release_preflight",
        ),
        (
            "artifact-ids: ${{ needs.release_preflight.outputs.staged_driver_artifact_id }}\n",
            "artifact-ids: ${{ needs.release_preflight.outputs.staged_driver_artifact_id }}\n          run-id: 42\n",
            "aggregate",
        ),
        (
            "fromJSON(needs.release_preflight.outputs.staged_driver_attempt) <= fromJSON(github.run_attempt)",
            "fromJSON(needs.release_preflight.outputs.staged_driver_attempt) <= 999",
            "aggregate",
        ),
        (
            "${{ needs.release_preflight.outputs.staged_driver_sha256 }}  ${{ runner.temp }}/staged-release-driver-download/cockpit-ci-verify-release-helper",
            "${{ needs.release_preflight.outputs.staged_driver_sha256 }}  fake-driver",
            "aggregate",
        ),
        (
            "      - name: Restore the exact staged N-1 artifact on rerun\n",
            "      - run: cargo build --bin cockpit-ci-verify-release-helper\n      - name: Restore the exact staged N-1 artifact on rerun\n",
            "staged_adopter_acceptance",
        ),
        (
            "UPGRADE_RESUME_ACCEPTANCE: ${{ steps.restore_staged_upgrade.outputs.resume }}",
            "UPGRADE_RESUME_ACCEPTANCE: ${{ steps.restore_staged_install.outputs.resume }}",
            "staged_adopter_acceptance",
        ),
        (
            "name: staged-adopter-upgrade-${{ github.run_id }}-${{ github.run_attempt }}",
            "name: staged-adopter-acceptance-${{ github.run_id }}-${{ github.run_attempt }}",
            "staged_adopter_acceptance",
        ),
        (
            "run-staged-pair'",
            "dispatch-staged install run'",
            "staged_adopter_acceptance",
        ),
        (
            "        id: seal_staged_upgrade\n        if: always() && steps.install_staged_driver.outcome == 'success'",
            "        id: seal_staged_upgrade\n        if: always()",
            "staged_adopter_acceptance",
        ),
    ] {
        let workflow = replace(RELEASE, before, after);
        let error = validate_release_manifest_wiring(&workflow).unwrap_err();
        assert!(error.contains(job), "{error}");
    }
}

#[test]
fn independent_candidate_verify_rejects_unbound_reused_or_skipped_tool_execution() {
    for_each_line_ending(RELEASE, check_independent_candidate_verify_mutations);
}

fn check_independent_candidate_verify_mutations(release: &str) {
    assert_eq!(validate_release_manifest_wiring(release), Ok(()));
    for (good, bad) in [
        (
            "artifact-ids: ${{ needs.release_preflight.outputs.staged_driver_artifact_id }}",
            "artifact-ids: ${{ needs.release_preflight.outputs.staged_driver_artifact_id }}\n          run-id: 42",
        ),
        (
            "${{ needs.release_preflight.outputs.staged_driver_sha256 }}  ",
            "${{ github.workflow_sha }}  ",
        ),
        (
            "      - name: Verify manifest, checksums, and archive members\n",
            "      - name: Verify manifest, checksums, and archive members\n        if: false\n",
        ),
    ] {
        let workflow =
            replace_between(release, "\n  verify:\n", "\n  smoke_homebrew:\n", good, bad);
        let error = validate_release_manifest_wiring(&workflow).unwrap_err();
        assert!(error.contains("verify"), "{error}");
    }
}
