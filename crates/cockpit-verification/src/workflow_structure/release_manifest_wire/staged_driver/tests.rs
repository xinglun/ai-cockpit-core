use super::super::validate_release_manifest_wiring;
use crate::workflow_structure::test_fixtures::replace;

const RELEASE: &str = include_str!("../../../../../../.github/workflows/release.yml");

#[test]
fn staged_acceptance_shares_one_pinned_driver_without_allowing_transport_or_execution_bypasses() {
    assert_eq!(validate_release_manifest_wiring(RELEASE), Ok(()));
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
            "staged_adopter_acceptance",
        ),
        (
            "fromJSON(needs.release_preflight.outputs.staged_driver_attempt) <= fromJSON(github.run_attempt)",
            "fromJSON(needs.release_preflight.outputs.staged_driver_attempt) <= 999",
            "staged_adopter_acceptance",
        ),
        (
            "${{ needs.release_preflight.outputs.staged_driver_sha256 }}  ${{ runner.temp }}/staged-release-driver-download/cockpit-ci-verify-release-helper",
            "${{ needs.release_preflight.outputs.staged_driver_sha256 }}  fake-driver",
            "staged_adopter_acceptance",
        ),
        (
            "      - name: Restore the exact staged N-1 artifact on rerun\n",
            "      - run: cargo build --bin cockpit-ci-verify-release-helper\n      - name: Restore the exact staged N-1 artifact on rerun\n",
            "staged_adopter_upgrade_acceptance",
        ),
        (
            "      - name: Seal staged N-1 attempt binding\n        if: always() && steps.install_staged_driver.outcome == 'success'",
            "      - name: Seal staged N-1 attempt binding\n        if: always()",
            "staged_adopter_upgrade_acceptance",
        ),
    ] {
        let workflow = replace(RELEASE, before, after);
        let error = validate_release_manifest_wiring(&workflow).unwrap_err();
        assert!(error.contains(job), "{error}");
    }
}
