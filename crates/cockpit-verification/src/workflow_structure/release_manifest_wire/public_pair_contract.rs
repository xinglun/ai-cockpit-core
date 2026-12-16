use super::super::{Fields, action, disallow, exact, expect, map, node, step, value};

pub(super) fn verify(jobs: &Fields<'_>) -> Result<(), String> {
    disallow(jobs, &["adopter_upgrade_acceptance"])?;
    let job = map(jobs, "adopter_acceptance")?;
    let route = "always() && needs.public_acceptance_driver.result == 'success' &&
      ((needs.release_input_preflight.outputs.plan_mode == 'independent_public_acceptance') ||
       ((needs.release_input_preflight.outputs.plan_mode == 'normal_release' || needs.release_input_preflight.outputs.plan_mode == 'source_only_release') && needs.publish_handoff.result == 'success' && needs.build.result == 'success') ||
       (needs.release_input_preflight.outputs.plan_mode == 'historical_tag_recovery' && needs.publish_handoff.result == 'success' && needs.build.result == 'success') ||
       (needs.release_input_preflight.outputs.plan_mode == 'post_release_acceptance' && needs.publish_handoff.result == 'success' && needs.post_release_helper.result == 'success'))";
    if !node(job, "if")?
        .scalar()?
        .split_ascii_whitespace()
        .eq(route.split_ascii_whitespace())
    {
        return Err(
            "public acceptance pair must preserve the exact publication/recovery route".into(),
        );
    }
    exact(
        map(job, "permissions")?,
        &[("contents", "read"), ("actions", "read")],
    )?;
    let outputs = map(job, "outputs")?;
    exact(
        outputs,
        &[
            (
                "install",
                "${{ steps.public_pair.outputs.install == 'success' && steps.upload_public_install.outcome == 'success' && 'success' || steps.public_pair.outputs.install == 'skipped' && 'skipped' || 'failure' }}",
            ),
            (
                "upgrade",
                "${{ steps.public_pair.outputs.upgrade == 'success' && steps.upload_public_upgrade.outcome == 'success' && 'success' || 'failure' }}",
            ),
        ],
    )?;
    let steps = node(job, "steps")?.seq()?;
    let pair = step(steps, "public acceptance pair", |fields| {
        value(fields, "id", "public_pair")
    })?;
    expect(pair.1, "timeout-minutes", "45")?;
    disallow(pair.1, &["continue-on-error", "working-directory", "if"])?;
    exact(
        map(pair.1, "env")?,
        &[
            ("GH_TOKEN", "${{ github.token }}"),
            (
                "RELEASE_PLAN_MODE",
                "${{ needs.release_input_preflight.outputs.plan_mode }}",
            ),
            ("INPUT_FROM_TAG", "${{ github.event.inputs.from_tag }}"),
            (
                "PUBLIC_INSTALL_READY",
                "${{ github.run_attempt == 1 || steps.restore_public_install.outcome == 'success' }}",
            ),
            (
                "PUBLIC_UPGRADE_READY",
                "${{ steps.release_pair.outcome == 'success' && (github.run_attempt == 1 || (needs.release_input_preflight.outputs.plan_mode == 'source_only_release' && github.event.inputs.from_tag == '') || steps.restore_public_upgrade.outcome == 'success') && (needs.release_input_preflight.outputs.plan_mode != 'independent_public_acceptance' || steps.restore_selected_public_handoff.outcome == 'success') }}",
            ),
            (
                "COCKPIT_RELEASE_BIN",
                "${{ github.workspace }}/tools/cockpit-release",
            ),
            ("ACCEPTANCE_ATTEMPT", "${{ github.run_attempt }}"),
            (
                "RELEASE_TAG",
                "${{ github.event.inputs.to_tag || github.ref_name }}",
            ),
            ("EVENT_NAME", "${{ github.event_name }}"),
            ("FROM_TAG", "${{ steps.release_pair.outputs.from_tag }}"),
            ("TO_TAG", "${{ steps.release_pair.outputs.to_tag }}"),
            (
                "TARGET",
                "${{ github.event.inputs.target || 'x86_64-unknown-linux-gnu' }}",
            ),
        ],
    )?;
    let close = r#""$RUNNER_TEMP/release-public-driver/release/cockpit-ci-release-close""#;
    for (id, operation, condition) in [
        (
            "restore_public_install",
            "restore-public-install",
            Some(
                "github.run_attempt > 1 && needs.release_input_preflight.outputs.plan_mode != 'independent_public_acceptance'",
            ),
        ),
        (
            "restore_selected_public_handoff",
            "restore-selected-handoff",
            Some(
                "needs.release_input_preflight.outputs.plan_mode == 'independent_public_acceptance'",
            ),
        ),
        (
            "restore_public_upgrade",
            "restore-public-upgrade",
            Some(
                "github.run_attempt > 1 && !(needs.release_input_preflight.outputs.plan_mode == 'source_only_release' && github.event.inputs.from_tag == '')",
            ),
        ),
        ("release_pair", "select-public-pair", None),
    ] {
        let prep = step(steps, id, |fields| value(fields, "id", id))?;
        if prep.0 >= pair.0 {
            return Err("public role preparation must precede the joint launcher".into());
        }
        expect(prep.1, "run", &format!("{close} {operation}"))?;
        expect(prep.1, "continue-on-error", "true")?;
        if let Some(condition) = condition {
            if !node(prep.1, "if")?
                .scalar()?
                .split_ascii_whitespace()
                .eq(condition.split_ascii_whitespace())
            {
                return Err(format!("public {id} has different mode admission"));
            }
        } else {
            disallow(prep.1, &["if"])?;
        }
    }
    for (id, condition, artifact, dir) in [
        (
            "upload_public_install",
            "always() && needs.release_input_preflight.outputs.plan_mode != 'independent_public_acceptance'",
            "release-adopter-acceptance-${{ github.event.inputs.to_tag || github.ref_name }}-${{ github.run_id }}-${{ github.run_attempt }}",
            "${{ runner.temp }}/release-adopter-acceptance/",
        ),
        (
            "upload_public_upgrade",
            "always()",
            "release-adopter-upgrade-${{ github.event.inputs.to_tag || github.ref_name || github.run_id }}-${{ github.run_id }}-${{ github.run_attempt }}",
            "${{ runner.temp }}/release-adopter-upgrade/",
        ),
    ] {
        let upload = step(steps, id, |fields| value(fields, "id", id))?;
        if upload.0 <= pair.0 {
            return Err("public role upload must follow execution".into());
        }
        action(upload.1, "actions/upload-artifact")?;
        disallow(upload.1, &["continue-on-error"])?;
        expect(upload.1, "if", condition)?;
        exact(
            map(upload.1, "with")?,
            &[
                ("name", artifact),
                ("path", dir),
                ("if-no-files-found", "error"),
                ("include-hidden-files", "true"),
                ("retention-days", "30"),
            ],
        )?;
    }
    Ok(())
}
