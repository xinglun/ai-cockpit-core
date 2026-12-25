use super::{Node, parse};
use crate::action_runtime_policy::has_approved_action_pin;
use std::{borrow::Cow, collections::BTreeMap};

type Fields<'a> = BTreeMap<Cow<'a, str>, Node<'a>>;

fn field<'a, 's>(fields: &'a Fields<'s>, key: &str) -> Result<&'a Node<'s>, String> {
    fields.get(key).ok_or_else(|| format!("missing {key}"))
}

fn matches(actual: &Node<'_>, expected: &Node<'_>, toolchain: &str) -> Result<(), String> {
    match (actual, expected) {
        (Node::Map(actual), Node::Map(expected)) => {
            let display_name = !expected.contains_key("name")
                && (expected.contains_key("run") || expected.contains_key("uses"))
                && actual.contains_key("name");
            if display_name {
                field(actual, "name")?.scalar()?;
            }
            if actual.len() != expected.len() + usize::from(display_name) {
                return Err("unexpected mapping fields".into());
            }
            for (key, expected) in expected {
                let actual = field(actual, key)?;
                let result = match key.as_ref() {
                    "uses" => {
                        let reference = actual.scalar()?;
                        if !has_approved_action_pin(reference)
                            || reference.split_once('@').map(|(action, _)| action)
                                != Some(expected.scalar()?)
                        {
                            return Err("action is not the approved pinned reference".into());
                        }
                        Ok(())
                    }
                    "retention-days" => actual
                        .scalar()?
                        .parse::<u16>()
                        .ok()
                        .filter(|days| *days > 0)
                        .map(|_| ())
                        .ok_or_else(|| "artifact retention must be positive".into()),
                    "runs-on" if expected.scalar()? == "PROFILE_LINUX_RUNNER" => (actual
                        .scalar()?
                        == super::workflow_profile::PROFILE
                            .platform("x86_64-unknown-linux-gnu")
                            .runner_image)
                        .then_some(())
                        .ok_or_else(|| "runner differs from registered Linux platform".into()),
                    "name" if expected.scalar()? == "PROFILE_NATIVE_PREFLIGHT" => (actual
                        .scalar()?
                        == super::workflow_profile::PROFILE
                            .evidence_names
                            .native_preflight)
                        .then_some(())
                        .ok_or_else(|| {
                            "native preflight artifact differs from registered evidence binding"
                                .into()
                        }),
                    "toolchain" if expected.scalar()? == "PINNED_RUST" => (actual.scalar()?
                        == toolchain)
                        .then_some(())
                        .ok_or_else(|| "Rust toolchain differs from the producer".into()),
                    _ => matches(actual, expected, toolchain),
                };
                result.map_err(|error| format!("{key}: {error}"))?;
            }
            Ok(())
        }
        (Node::Sequence(actual), Node::Sequence(expected)) if actual.len() == expected.len() => {
            for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
                matches(actual, expected, toolchain)
                    .map_err(|error| format!("step or dependency {}: {error}", index + 1))?;
            }
            Ok(())
        }
        (Node::Scalar(actual, _), Node::Scalar(expected, _)) if actual == expected => Ok(()),
        _ => Err("unexpected release close value or shape".into()),
    }
}

fn mentions_writer(node: &Node<'_>) -> bool {
    match node {
        Node::Map(fields) => fields.values().any(mentions_writer),
        Node::Sequence(nodes) => nodes.iter().any(mentions_writer),
        Node::Scalar(data, _) => [
            "close_writer_",
            "release-close-writer",
            "export-writer-identity",
        ]
        .iter()
        .any(|marker| data.contains(marker)),
    }
}

fn producer<'a>(job: &'a Fields<'_>, verified_early_end: usize) -> Result<&'a str, String> {
    let outputs = field(job, "outputs")?.map()?;
    for (key, value) in [
        (
            "close_writer_sha256",
            "${{ steps.close_writer_identity.outputs.sha256 }}",
        ),
        (
            "close_writer_attempt",
            "${{ steps.close_writer_identity.outputs.attempt }}",
        ),
        ("allows_close", "${{ steps.resolve.outputs.allows_close }}"),
        ("plan_mode", "${{ steps.resolve.outputs.plan_mode }}"),
        ("plan_digest", "${{ steps.resolve.outputs.plan_digest }}"),
        (
            "governance_work_item_id",
            "${{ steps.resolve.outputs.work_item_id }}",
        ),
        (
            "governance_contract_digest",
            "${{ steps.resolve.outputs.contract_digest }}",
        ),
        (
            "reuse_acceptance_run_id",
            "${{ steps.resolve.outputs.reuse_acceptance_run_id }}",
        ),
    ] {
        if field(outputs, key)?.scalar()? != value {
            return Err(format!("close writer producer output was changed: {key}"));
        }
    }
    if field(job, "runs-on")?.scalar()?
        != crate::workflow_structure::workflow_profile::PROFILE
            .platform("x86_64-unknown-linux-gnu")
            .runner_image
            .as_str()
        || ["defaults", "env", "strategy", "continue-on-error"]
            .into_iter()
            .any(|key| job.contains_key(key))
    {
        return Err("unexpected ambient close-writer producer settings".into());
    }
    let steps = field(job, "steps")?.seq()?;
    let mut resolve = None;
    let mut rust = None;
    for (index, node) in steps.iter().enumerate() {
        let step = node.map()?;
        if step.get("id").map(Node::scalar).transpose()? == Some("resolve") {
            if resolve.replace(index).is_some()
                || field(step, "run")?.scalar()?
                    != "cargo run --locked --quiet --manifest-path tests/ci/gate-plan-artifact/Cargo.toml --target-dir \"$RUNNER_TEMP/release-preflight-driver\" --bin cockpit-ci-verify-release-helper -- resolve-release-plan"
            {
                return Err("writer must follow the exact typed plan producer".into());
            }
            matches(node, &parse(RESOLVE_STEP)?, "")
                .map_err(|error| format!("close plan producer: {error}"))?;
        }
        if let Some(reference) = step.get("uses")
            && let Some(("dtolnay/rust-toolchain", _)) = reference.scalar()?.split_once('@')
        {
            let toolchain = field(field(step, "with")?.map()?, "toolchain")?.scalar()?;
            let parts: Vec<_> = toolchain.split('.').collect();
            if parts.len() != 3
                || parts
                    .iter()
                    .any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()))
                || rust.replace((index, toolchain)).is_some()
            {
                return Err("writer Rust toolchain must be one pinned numeric release".into());
            }
            matches(
                node,
                &parse("uses: dtolnay/rust-toolchain\nwith: {toolchain: PINNED_RUST}")?,
                toolchain,
            )?;
        }
    }
    let resolve = resolve.ok_or("missing writer plan producer")?;
    let (rust_index, toolchain) = rust.ok_or("missing writer Rust toolchain setup")?;
    if rust_index >= resolve {
        return Err("writer Rust toolchain must be selected before the plan".into());
    }
    let expected = parse(PRODUCER_STEPS)?;
    let expected = expected.seq()?;
    if verified_early_end <= resolve {
        return Err("verified early review must follow release plan resolution".into());
    }
    let start = verified_early_end + 1;
    let end = start + expected.len();
    let actual = steps
        .get(start..end)
        .ok_or("missing writer producer steps")?;
    for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        matches(actual, expected, toolchain)
            .map_err(|error| format!("producer step {}: {error}", index + 1))?;
    }
    if steps[..start]
        .iter()
        .chain(&steps[end..])
        .any(mentions_writer)
    {
        return Err("alternate producer step references the reserved close-writer chain".into());
    }
    Ok(toolchain)
}

fn reserve_pending_outside_close(jobs: &Fields<'_>) -> Result<(), String> {
    const PENDING_NAME: &str = "Close is pending without a Rust writer; rerun the close job";
    const BOTH_FAILED: &str = "steps.close_writer.outcome != 'success' && steps.close_writer_restored.outcome != 'success'";
    for (name, job) in jobs {
        if name == "release_close" {
            continue;
        }
        let Some(steps) = job.map()?.get("steps") else {
            continue;
        };
        for step in steps.seq()? {
            let fields = step.map()?;
            let named_pending =
                fields.get("name").map(Node::scalar).transpose()? == Some(PENDING_NAME);
            let guarded_pending = fields
                .get("if")
                .map(Node::scalar)
                .transpose()?
                .is_some_and(|guard| guard.contains(BOTH_FAILED));
            if named_pending || guarded_pending {
                return Err(format!(
                    "{name}: pending close is reserved for release_close"
                ));
            }
        }
    }
    Ok(())
}

pub fn validate_release_close_writer(source: &str) -> Result<(), String> {
    let workflow = parse(source)?;
    let root = workflow.map()?;
    if root.contains_key("defaults") {
        return Err("release close cannot inherit alternate shell defaults".into());
    }
    matches(field(root, "env")?, &parse("CARGO_TERM_COLOR: never")?, "")?;
    let jobs = field(root, "jobs")?.map()?;
    reserve_pending_outside_close(jobs)?;
    let verified_early_end = super::hci_formal_wiring::validated_release_early_end(root)?;
    let toolchain = producer(
        field(jobs, "release_input_preflight")?.map()?,
        verified_early_end,
    )
    .map_err(|error| format!("release_input_preflight: {error}"))?;
    validate_publish(field(jobs, "publish")?.map()?, toolchain)?;
    matches(field(jobs, "release_close")?, &parse(CLOSE_JOB)?, toolchain)
        .map_err(|error| format!("release_close: {error}"))
}

fn validate_publish(job: &Fields<'_>, toolchain: &str) -> Result<(), String> {
    if ["env", "defaults", "strategy", "continue-on-error"]
        .into_iter()
        .any(|key| job.contains_key(key))
    {
        return Err("publish: alternate ambient execution settings are forbidden".into());
    }
    matches(
        field(job, "permissions")?,
        &parse("contents: write")?,
        toolchain,
    )?;
    matches(field(job, "steps")?, &parse(PUBLISH_STEPS)?, toolchain)
        .map_err(|error| format!("publish: immutable late tag and provider acceptance: {error}"))
}

const PUBLISH_STEPS: &str = r###"
- uses: actions/checkout
  with:
    fetch-depth: 0
    persist-credentials: false
- uses: actions/download-artifact
  with:
    name: ai-cockpit-candidate
    path: dist
- uses: actions/download-artifact
  with:
    name: provider-release-state
    path: provider-state
- uses: actions/download-artifact
  with:
    name: cockpit-release-tool-ubuntu-x86_64
    path: tools
- uses: actions/checkout
  with:
    ref: ${{ github.workflow_sha }}
    path: target/release-provider-driver-source
    persist-credentials: false
- uses: dtolnay/rust-toolchain
  with:
    toolchain: PINNED_RUST
- shell: bash
  run: cargo run --locked --offline --quiet --manifest-path target/release-provider-driver-source/tests/ci/repository-prechecks/Cargo.toml -- release-fresh-run
- if: github.event.inputs.source_only_release_branch == 'true'
  uses: actions/download-artifact
  with:
    name: source-gate-receipts
    path: target/release-native-publish-evidence
- if: github.event.inputs.source_only_release_branch == 'true'
  uses: actions/download-artifact
  with:
    name: PROFILE_NATIVE_PREFLIGHT
    path: target/release-native-publish-plan
- if: github.event.inputs.source_only_release_branch == 'true'
  id: independent_tag_readiness
  env:
    GH_TOKEN: ${{ github.token }}
    RELEASE_TAG: ${{ github.event.inputs.to_tag }}
    RELEASE_PLAN_DIGEST: ${{ needs.release_input_preflight.outputs.plan_digest }}
  run: cargo run --quiet --locked --release --manifest-path target/release-provider-driver-source/tests/ci/gate-plan-artifact/Cargo.toml --target-dir "$RUNNER_TEMP/release-provider-driver" --bin cockpit-ci-verify-release-helper -- prepare-independent-tag
- if: github.event.inputs.source_only_release_branch == 'true'
  uses: actions/upload-artifact
  with:
    name: release-tag-readiness-${{ github.run_id }}-${{ github.run_attempt }}
    path: target/release-tag-readiness.json
    if-no-files-found: error
    retention-days: POSITIVE_LITERAL
- if: github.event.inputs.source_only_release_branch == 'true'
  id: independent_tag_creation
  timeout-minutes: 12
  env:
    GH_TOKEN: ${{ github.token }}
    RELEASE_TAG: ${{ github.event.inputs.to_tag }}
    RELEASE_PLAN_DIGEST: ${{ needs.release_input_preflight.outputs.plan_digest }}
  run: cargo run --quiet --locked --release --manifest-path target/release-provider-driver-source/tests/ci/gate-plan-artifact/Cargo.toml --target-dir "$RUNNER_TEMP/release-provider-driver" --bin cockpit-ci-verify-release-helper -- create-independent-tag
- shell: bash
  id: release_identity
  env:
    GH_TOKEN: ${{ github.token }}
    RELEASE_TAG: ${{ github.event.inputs.to_tag || github.ref_name }}
    INPUT_SOURCE_ONLY_RELEASE_BRANCH: ${{ github.event.inputs.source_only_release_branch || 'false' }}
    RELEASE_PLAN_DIGEST: ${{ needs.release_input_preflight.outputs.plan_digest }}
  run: cargo run --quiet --locked --release --manifest-path target/release-provider-driver-source/tests/ci/gate-plan-artifact/Cargo.toml --target-dir "$RUNNER_TEMP/release-provider-driver" --bin cockpit-ci-verify-release-helper -- recheck-provider-identity
- uses: softprops/action-gh-release
  if: steps.release_identity.outputs.state == 'new'
  with:
    tag_name: ${{ github.event.inputs.to_tag || github.ref_name }}
    files: |
      dist/release-manifest.json
      dist/SHA256SUMS
      dist/Formula/ai-cockpit.rb
      dist/*.tar.gz
      dist/*.zip
      dist/ai-cockpit-v*-*.spdx.json
    generate_release_notes: true
"###;

const PRODUCER_STEPS: &str = r###"
  - id: close_writer_source
    if: steps.resolve.outputs.allows_close == 'true'
    continue-on-error: true
    uses: actions/checkout
    with:
      ref: ${{ github.workflow_sha }}
      path: target/release-close-writer-source
      persist-credentials: false
  - id: close_writer_preflight_deadline
    if: success() && !cancelled() && steps.close_writer_source.outcome == 'success'
    continue-on-error: true
    timeout-minutes: 15
    run: cargo build --locked --release --manifest-path target/release-close-writer-source/tests/ci/release-close-deadline/Cargo.toml --bin cockpit-ci-release-close-deadline --target-dir "$RUNNER_TEMP/release-close-deadline-preflight"
  - id: close_writer_identity
    if: success() && !cancelled() && steps.close_writer_preflight_deadline.outcome == 'success'
    continue-on-error: true
    env:
      CARGO_TARGET_DIR: ${{ runner.temp }}/release-close-writer-preflight
    run: 'exec "$RUNNER_TEMP/release-close-deadline-preflight/release/cockpit-ci-release-close-deadline" 900 -- cargo run --locked --release --manifest-path target/release-close-writer-source/tests/ci/gate-plan-artifact/Cargo.toml --bin cockpit-ci-release-close -- export-writer-identity'
  - if: steps.close_writer_identity.outcome == 'success'
    continue-on-error: true
    uses: actions/upload-artifact
    with:
      name: release-close-writer-${{ github.run_id }}-${{ steps.close_writer_identity.outputs.attempt }}
      path: ${{ runner.temp }}/release-close-writer-preflight/release/cockpit-ci-release-close
      if-no-files-found: error
      retention-days: POSITIVE_LITERAL
"###;

const CLOSE_JOB: &str = r###"
if: >-
  always() &&
  needs.release_input_preflight.outputs.allows_close == 'true' &&
  (needs.release_input_preflight.outputs.plan_mode == 'normal_release' ||
   needs.release_input_preflight.outputs.plan_mode == 'post_release_acceptance' ||
   needs.release_input_preflight.outputs.plan_mode == 'close_only')
needs: [publish_handoff, post_release_version_consistency, adopter_acceptance, release_input_preflight]
runs-on: PROFILE_LINUX_RUNNER
permissions:
  contents: read
  actions: read
timeout-minutes: 60
steps:
  - uses: actions/checkout
    with:
      fetch-depth: 0
      persist-credentials: false
  - id: close_writer_download
    if: needs.release_input_preflight.outputs.close_writer_sha256 != '' && needs.release_input_preflight.outputs.close_writer_attempt != ''
    continue-on-error: true
    uses: actions/download-artifact
    with:
      name: release-close-writer-${{ github.run_id }}-${{ needs.release_input_preflight.outputs.close_writer_attempt }}
      path: ${{ runner.temp }}/release-close-writer-download
  - id: close_writer_source_mode
    if: success() && !cancelled() && steps.close_writer_download.outcome == 'success'
    continue-on-error: true
    run: '/usr/bin/test -f "$RUNNER_TEMP/release-close-writer-download/cockpit-ci-release-close" -a ! -L "$RUNNER_TEMP/release-close-writer-download/cockpit-ci-release-close"'
  - id: close_writer_source_checksum
    if: success() && !cancelled() && steps.close_writer_source_mode.outcome == 'success'
    continue-on-error: true
    shell: '/usr/bin/sha256sum --strict --check "{0}"'
    run: |
      ${{ needs.release_input_preflight.outputs.close_writer_sha256 }}  ${{ runner.temp }}/release-close-writer-download/cockpit-ci-release-close
  - id: close_writer_staged
    if: success() && !cancelled() && steps.close_writer_source_checksum.outcome == 'success'
    continue-on-error: true
    run: '/usr/bin/install -D -m 0755 -- "$RUNNER_TEMP/release-close-writer-download/cockpit-ci-release-close" "$RUNNER_TEMP/release-close-writer/release/.cockpit-ci-release-close.staged"'
  - id: close_writer_staged_mode
    if: success() && !cancelled() && steps.close_writer_staged.outcome == 'success'
    continue-on-error: true
    run: '/usr/bin/test -f "$RUNNER_TEMP/release-close-writer/release/.cockpit-ci-release-close.staged" -a ! -L "$RUNNER_TEMP/release-close-writer/release/.cockpit-ci-release-close.staged"'
  - id: close_writer_staged_checksum
    if: success() && !cancelled() && steps.close_writer_staged_mode.outcome == 'success'
    continue-on-error: true
    shell: '/usr/bin/sha256sum --strict --check "{0}"'
    run: |
      ${{ needs.release_input_preflight.outputs.close_writer_sha256 }}  ${{ runner.temp }}/release-close-writer/release/.cockpit-ci-release-close.staged
  - id: close_writer_probed
    if: success() && !cancelled() && steps.close_writer_staged_checksum.outcome == 'success'
    continue-on-error: true
    run: '"$RUNNER_TEMP/release-close-writer/release/.cockpit-ci-release-close.staged" probe-writer'
  - id: close_writer_restored
    if: success() && !cancelled() && steps.close_writer_probed.outcome == 'success'
    continue-on-error: true
    run: '/usr/bin/mv --no-copy -T -- "$RUNNER_TEMP/release-close-writer/release/.cockpit-ci-release-close.staged" "$RUNNER_TEMP/release-close-writer/release/cockpit-ci-release-close"'
  - id: close_rust
    if: success() && !cancelled()
    continue-on-error: true
    uses: dtolnay/rust-toolchain
    with:
      toolchain: PINNED_RUST
  - id: close_writer_local_source
    if: success() && !cancelled() && steps.close_rust.outcome == 'success' && steps.close_writer_restored.outcome != 'success'
    continue-on-error: true
    uses: actions/checkout
    with:
      ref: ${{ github.workflow_sha }}
      path: target/release-close-writer-local-source
      persist-credentials: false
  - id: close_writer_fallback_deadline
    if: success() && !cancelled() && steps.close_writer_local_source.outcome == 'success'
    continue-on-error: true
    timeout-minutes: 15
    run: cargo build --locked --release --manifest-path target/release-close-writer-local-source/tests/ci/release-close-deadline/Cargo.toml --bin cockpit-ci-release-close-deadline --target-dir "$RUNNER_TEMP/release-close-deadline-fallback"
  - id: close_writer
    if: success() && !cancelled() && steps.close_writer_local_source.outcome == 'success' && steps.close_writer_fallback_deadline.outcome == 'success'
    continue-on-error: true
    env:
      CARGO_TARGET_DIR: ${{ runner.temp }}/release-close-writer
    run: 'exec "$RUNNER_TEMP/release-close-deadline-fallback/release/cockpit-ci-release-close-deadline" 900 -- cargo run --locked --release --manifest-path target/release-close-writer-local-source/tests/ci/gate-plan-artifact/Cargo.toml --bin cockpit-ci-release-close -- probe-writer'
  - if: always()
    continue-on-error: true
    uses: actions/download-artifact
    with:
      name: release-input-preflight
      path: close-inputs/preflight
  - if: needs.release_input_preflight.outputs.plan_mode == 'close_only' && (steps.close_writer.outcome == 'success' || steps.close_writer_restored.outcome == 'success')
    env:
      GH_TOKEN: ${{ github.token }}
      SOURCE_RUN_ID: ${{ github.event.inputs.reuse_acceptance_run_id }}
      CURRENT_RUN_ID: ${{ github.run_id }}
      RELEASE_TAG: ${{ github.event.inputs.to_tag }}
    run: '"$RUNNER_TEMP/release-close-writer/release/cockpit-ci-release-close" restore-recovery'
  - uses: actions/download-artifact
    if: always() && needs.publish_handoff.result == 'success'
    continue-on-error: true
    with:
      name: ai-cockpit-publish-handoff-${{ github.run_id }}-${{ github.run_attempt }}
      path: close-inputs/handoff
  - uses: actions/download-artifact
    if: always() && needs.post_release_version_consistency.result == 'success'
    continue-on-error: true
    with:
      name: post-release-version-consistency-${{ github.run_id }}-${{ github.run_attempt }}
      path: close-inputs/version
  - uses: actions/download-artifact
    if: always() && needs.adopter_acceptance.result != 'cancelled' && needs.adopter_acceptance.outputs.install == 'success'
    continue-on-error: true
    with:
      name: release-adopter-acceptance-${{ github.event.inputs.to_tag || github.ref_name }}-${{ github.run_id }}-${{ github.run_attempt }}
      path: close-inputs/install
  - uses: actions/download-artifact
    if: always() && needs.adopter_acceptance.result != 'cancelled' && needs.adopter_acceptance.outputs.upgrade == 'success'
    continue-on-error: true
    with:
      name: release-adopter-upgrade-${{ github.event.inputs.to_tag || github.ref_name }}-${{ github.run_id }}-${{ github.run_attempt }}
      path: close-inputs/upgrade
  - if: github.run_attempt > 1 && (steps.close_writer.outcome == 'success' || steps.close_writer_restored.outcome == 'success')
    env:
      GH_TOKEN: ${{ github.token }}
      RELEASE_TAG: ${{ github.event.inputs.to_tag || github.ref_name }}
    run: '"$RUNNER_TEMP/release-close-writer/release/cockpit-ci-release-close" restore-rerun'
  - id: close_validator_deadline
    if: success() && !cancelled() && steps.close_rust.outcome == 'success' && steps.close_writer_fallback_deadline.outcome != 'success'
    continue-on-error: true
    timeout-minutes: 15
    run: cargo build --locked --release --manifest-path tests/ci/release-close-deadline/Cargo.toml --bin cockpit-ci-release-close-deadline --target-dir "$RUNNER_TEMP/release-close-deadline-validator"
  - id: close_validator
    if: success() && !cancelled() && steps.close_rust.outcome == 'success' && (steps.close_writer_fallback_deadline.outcome == 'success' || steps.close_validator_deadline.outcome == 'success')
    continue-on-error: true
    env:
      CARGO_TARGET_DIR: ${{ runner.temp }}/release-close-validator
      CARGO_INCREMENTAL: 0
      RELEASE_CLOSE_DEADLINE: ${{ steps.close_writer_fallback_deadline.outcome == 'success' && format('{0}/release-close-deadline-fallback/release/cockpit-ci-release-close-deadline', runner.temp) || format('{0}/release-close-deadline-validator/release/cockpit-ci-release-close-deadline', runner.temp) }}
    run: 'exec "$RELEASE_CLOSE_DEADLINE" 900 -- cargo build --locked --release --package cockpit-cli --bin cockpit-release'
  - if: (steps.close_writer.outcome == 'success' || steps.close_writer_restored.outcome == 'success')
    env:
      GH_TOKEN: ${{ github.token }}
      VALIDATOR_BUILD: ${{ steps.close_validator.outcome }}
      TAG: ${{ github.event.inputs.to_tag || github.ref_name }}
      COMMIT: ${{ github.sha }}
      HANDOFF: ${{ needs.publish_handoff.result }}
      VERSION_CONSISTENCY: ${{ needs.post_release_version_consistency.result }}
      INSTALL: ${{ needs.adopter_acceptance.result == 'cancelled' && 'cancelled' || needs.adopter_acceptance.result == 'skipped' && 'skipped' || needs.adopter_acceptance.outputs.install || 'failure' }}
      UPGRADE: ${{ needs.adopter_acceptance.result == 'cancelled' && 'cancelled' || needs.adopter_acceptance.result == 'skipped' && 'skipped' || needs.adopter_acceptance.outputs.upgrade || 'failure' }}
      INPUT_PREFLIGHT: ${{ needs.release_input_preflight.result }}
      PLAN_MODE: ${{ needs.release_input_preflight.outputs.plan_mode }}
      PLAN_DIGEST: ${{ needs.release_input_preflight.outputs.plan_digest }}
      GOVERNANCE_WORK_ITEM_ID: ${{ needs.release_input_preflight.outputs.governance_work_item_id }}
      GOVERNANCE_CONTRACT_DIGEST: ${{ needs.release_input_preflight.outputs.governance_contract_digest }}
      SOURCE_RUN_ID: ${{ needs.release_input_preflight.outputs.reuse_acceptance_run_id || '' }}
    run: '"$RUNNER_TEMP/release-close-writer/release/cockpit-ci-release-close" write'
  - if: always() && (steps.close_writer.outcome == 'success' || steps.close_writer_restored.outcome == 'success')
    uses: actions/upload-artifact
    with:
      name: release-close-${{ github.event.inputs.to_tag || github.ref_name }}-${{ github.run_id }}-${{ github.run_attempt }}
      path: ${{ runner.temp }}/release-close/
      if-no-files-found: error
      retention-days: POSITIVE_LITERAL
  - if: always() && (steps.close_writer.outcome == 'success' || steps.close_writer_restored.outcome == 'success')
    run: '"$RUNNER_TEMP/release-close-writer/release/cockpit-ci-release-close" require-passed'
  - name: Close is pending without a Rust writer; rerun the close job
    id: close_writer_unavailable
    if: always() && steps.close_writer.outcome != 'success' && steps.close_writer_restored.outcome != 'success'
    run: /usr/bin/false
"###;

const RESOLVE_STEP: &str = r###"
id: resolve
shell: bash
env:
  ARCHIVED_DESTINATION_BINDING: ${{ steps.archived_provider.outputs.archived_destination_binding }}
  GH_TOKEN: ${{ github.token }}
  GITHUB_REPOSITORY: ${{ github.repository }}
  RESOLVER_SHA256: ${{ steps.release_resolver.outputs.sha256 }}
  EVENT_NAME: ${{ github.event_name }}
  INPUT_FROM_TAG: ${{ github.event.inputs.from_tag }}
  INPUT_TO_TAG: ${{ github.event.inputs.to_tag }}
  INPUT_WORK_ITEM_ID: ${{ github.event.inputs.work_item_id }}
  INPUT_CONTRACT_PATH: ${{ github.event.inputs.contract_path }}
  INPUT_SOURCE_WORK_ITEM_ID: ${{ github.event.inputs.source_work_item_id }}
  INPUT_SOURCE_CONTRACT_PATH: ${{ github.event.inputs.source_contract_path }}
  INPUT_SOURCE_ONLY_PULL_REQUEST: ${{ github.event.inputs.source_only_pull_request }}
  INPUT_SOURCE_ONLY_CI_RUN: ${{ github.event.inputs.source_only_ci_run }}
  INPUT_SOURCE_ONLY_RELEASE_BRANCH: ${{ github.event.inputs.source_only_release_branch || 'false' }}
  INPUT_RECOVERY_EVIDENCE_PATH: ${{ github.event.inputs.recovery_evidence_path }}
  INPUT_HANDOFF_RUN_ID: ${{ github.event.inputs.handoff_run_id }}
  PUBLISH_EXISTING_TAG: 'false'
  PUBLISH_CANDIDATE: ${{ github.event.inputs.publish_candidate || 'false' }}
  INPUT_POST_RELEASE_ACCEPTANCE: ${{ github.event.inputs.post_release_acceptance || 'false' }}
  INPUT_CLOSE_ONLY: ${{ github.event.inputs.close_only || 'false' }}
  INPUT_REUSE_RUN_ID: ${{ github.event.inputs.reuse_run_id }}
  INPUT_REUSE_ACCEPTANCE_RUN_ID: ${{ github.event.inputs.reuse_acceptance_run_id }}
run: cargo run --locked --quiet --manifest-path tests/ci/gate-plan-artifact/Cargo.toml --target-dir "$RUNNER_TEMP/release-preflight-driver" --bin cockpit-ci-verify-release-helper -- resolve-release-plan
"###;

#[cfg(test)]
mod static_sequence_tests {
    use super::*;

    #[test]
    fn current_release_composes_exact_early_review_and_close_writer() {
        let source = include_str!("../../../../.github/workflows/release.yml");
        assert!(validate_release_close_writer(source).is_ok());
        let expected_id = "id: release_proof_review_trust_preflight";
        assert_eq!(source.matches(expected_id).count(), 1);
        let missing_review = source.replace(expected_id, "id: unrelated_review");
        assert!(validate_release_close_writer(&missing_review).is_err());
        let writer =
            "      - name: Checkout immutable workflow source for the close evidence writer";
        assert_eq!(source.matches(writer).count(), 1);
        let unexpected_step = source.replace(
            writer,
            &format!("      - name: Unregistered step\n        run: echo fixture\n{writer}"),
        );
        assert!(validate_release_close_writer(&unexpected_step).is_err());
    }
}
