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

    fn steps(self) -> Vec<Vec<&'a [u8]>> {
        let mut lines = self.lines().peekable();
        std::iter::from_fn(|| {
            let header = lines.find(|line| line.starts_with(b"      - "))?;
            Some(
                std::iter::once(header)
                    .chain(std::iter::from_fn(|| {
                        lines.next_if(|line| !line.starts_with(b"      - "))
                    }))
                    .collect(),
            )
        })
        .collect()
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
        "cockpit-ci-verify-release-helper\" aggregate-release-candidate",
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

const VERIFIED_SOURCE_REF: &str =
    "          ref: ${{ needs.release_preflight.outputs.source_revision }}";

fn verified_build_inputs_failure(workflow: &[u8]) -> Option<String> {
    for name in ["build", "aggregate"] {
        let candidate = job(workflow, name);
        let first_checkout_ref = candidate
            .lines()
            .skip_while(|line| !contains(line, "uses: actions/checkout@"))
            .skip(1)
            .take_while(|line| !line.starts_with(b"      - "))
            .find(|line| line.starts_with(b"          ref:"));
        if first_checkout_ref.map(<[u8]>::trim_ascii_end) != Some(VERIFIED_SOURCE_REF.as_bytes()) {
            return Some(format!(
                "{name} must checkout the verified preflight commit before any other source"
            ));
        }
        if let Some(marker) = candidate.first_missing(&[
            "VERIFIED_RELEASE_SOURCE_REVISION: ${{ needs.release_preflight.outputs.source_revision }}",
            "VERIFIED_RELEASE_SOURCE_TREE: ${{ needs.release_preflight.outputs.source_tree }}",
        ]) {
            return Some(format!("{name} must bind the verified commit and tree; missing {marker}"));
        }
    }

    let build = job(workflow, "build");
    let verify = "verify-build-source";
    let compile = "cargo build --locked --release --package cockpit-cli";
    let sbom = "bind-build-sbom --target";
    let seal = "verify-build-source --target";
    let upload = "name: ai-cockpit-${{ matrix.target }}";
    let ordered = build
        .lines()
        .position(|line| contains(line, verify) && !contains(line, seal))
        .zip(build.lines().position(|line| contains(line, compile)))
        .zip(build.lines().position(|line| contains(line, sbom)))
        .zip(build.lines().position(|line| contains(line, seal)))
        .zip(build.lines().position(|line| contains(line, upload)))
        .is_some_and(|((((verified, compiled), sbom_bound), sealed), uploaded)| {
            verified < compiled && compiled < sbom_bound && sbom_bound < sealed && sealed < uploaded
        });
    (!ordered).then(|| "build must verify the checkout before compiling and seal the archive and SBOM before upload".to_owned())
}
const EXECUTION_SOURCE: &str = "ref: ${{ github.sha }}";
const PUBLIC_SOURCE: &str = "ref: ${{ (github.event_name == 'workflow_dispatch' && github.event.inputs.to_tag) || github.ref }}";
const ACCEPTANCE_JOBS: [&str; 2] = ["staged_adopter_acceptance", "adopter_acceptance"];

fn unique_step(steps: &[Vec<&[u8]>], matches: impl Fn(&[&[u8]]) -> bool) -> Option<usize> {
    let mut positions = steps
        .iter()
        .enumerate()
        .filter_map(|(index, step)| matches(step).then_some(index));
    let index = positions.next()?;
    positions.next().is_none().then_some(index)
}

fn step_field(step: &[&[u8]], field: &[u8], expected: &[u8]) -> bool {
    step.iter()
        .filter_map(|line| line.strip_prefix(field))
        .map(<[u8]>::trim_ascii)
        .eq([expected])
}

pub(super) fn source_contract_binding_failure(workflow: &[u8]) -> Option<String> {
    let steps = job(workflow, "release_preflight").steps();
    let revision = b"${{ steps.bind_source_identity.outputs.source_revision }}";
    let source = unique_step(&steps, |step| {
        step.iter().any(|line| {
            line.starts_with(b"        uses: actions/checkout@")
                || line.starts_with(b"      - uses: actions/checkout@")
        }) && step_field(step, b"          path:", b"release-source")
    });
    let contract = unique_step(&steps, |step| {
        step_field(
            step,
            b"        run:",
            b"target/release/ai-cockpit __release-source-quality-preflight contract-gate",
        )
    });
    (!matches!(
        source.zip(contract),
        Some((checkout, gate))
            if checkout < gate
                && step_field(
                    &steps[checkout],
                    b"          ref:",
                    revision
                )
                && step_field(
                    &steps[gate],
                    b"          EXPECTED_RELEASE_SOURCE:",
                    revision
                )
    ))
    .then(|| "source-quality Contract verification must use the immutable source checkout".into())
}

pub(super) fn staged_candidate_binding_failure(workflow: &[u8]) -> Option<String> {
    let steps = job(workflow, "staged_adopter_acceptance").steps();
    let artifact = unique_step(&steps, |step| {
        step[0].starts_with(b"      - uses: actions/download-artifact@")
            && step_field(step, b"          name:", b"ai-cockpit-candidate")
    });
    let command = STAGED_PAIR;
    let acceptance = unique_step(&steps, |step| {
        step_field(step, b"        run:", command.as_bytes())
    });
    if !matches!(
        artifact.zip(acceptance),
        Some((download, run))
            if download < run
                && step_field(&steps[download], b"          path:", b"dist")
                && step_field(
                    &steps[run],
                    b"          CANDIDATE_DIR:",
                    b"${{ github.workspace }}/dist"
                )
    ) {
        return Some("staged acceptance pair must consume the candidate artifact".into());
    }
    None
}

pub(super) fn source_and_retry_failure(workflow: &[u8]) -> Option<String> {
    if let Some(failure) = verified_build_inputs_failure(workflow) {
        return Some(failure);
    }

    if let Some(failure) = source_contract_binding_failure(workflow).or_else(|| {
        job(workflow, "release_preflight").require(&[(
            "__release-source-quality-preflight plan-route",
            "release preflight route planning must use the immutable source revision",
        )])
    }) {
        return Some(failure);
    }

    for (name, source_argument, source_ref) in [
        (
            "staged_adopter_acceptance",
            "run-staged-pair",
            VERIFIED_SOURCE_REF.trim(),
        ),
        (
            "adopter_acceptance",
            r#"cockpit-ci-verify-release-helper" run-public-pair"#,
            PUBLIC_SOURCE,
        ),
    ] {
        if let Some(failure) = job(workflow, name).require(&[
            (
                EXECUTION_SOURCE,
                "must execute orchestration from github.sha",
            ),
            (
                source_ref,
                "must bind the exact preflight or published source identity",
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
        let steps = job(workflow, name).steps();
        let checkout = unique_step(&steps, |step| {
            step_field(step, b"          path:", b"release-source")
        });
        if !checkout.is_some_and(|index| {
            step_field(
                &steps[index],
                b"          ref:",
                source_ref.trim_start_matches("ref: ").as_bytes(),
            )
        }) {
            return Some(format!("{name} must checkout its exact release source"));
        }
    }

    if let Some(failure) = retry_failure(job(workflow, ACCEPTANCE_JOBS[0])) {
        return Some(format!("{} {failure}", ACCEPTANCE_JOBS[0]));
    }

    if let Some(failure) = staged_candidate_binding_failure(workflow) {
        return Some(failure);
    }

    let upgrade = job(workflow, ACCEPTANCE_JOBS[0]);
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
            ("id: restore_staged_install", "must expose the typed install resume decision"),
            ("id: restore_staged_upgrade", "must expose the typed upgrade resume decision"),
            ("dispatch-staged install restore", "must use the fail-closed install restorer"),
            ("dispatch-staged upgrade restore", "must use the fail-closed upgrade restorer"),
            ("RELEASE_PLAN_DIGEST: ${{ needs.release_input_preflight.outputs.plan_digest }}", "must bind retries to the current typed ReleasePlan digest"),
            ("RELEASE_SOURCE_REVISION: ${{ needs.release_input_preflight.outputs.release_source_revision }}", "must bind retries to the current immutable release source"),
            ("INSTALL_RESUME_ACCEPTANCE: ${{ steps.restore_staged_install.outputs.resume }}", "must derive install resume from verified artifact restoration"),
            ("UPGRADE_RESUME_ACCEPTANCE: ${{ steps.restore_staged_upgrade.outputs.resume }}", "must derive upgrade resume from verified artifact restoration"),
            (STAGED_PAIR, "must run both verified staged roles in one job"),
            ("dispatch-staged install seal", "must seal the install attempt independently"),
            ("dispatch-staged upgrade seal", "must seal the upgrade attempt independently"),
            ("RELEASE_VERIFY_WORKFLOW_CHECKOUT: ${{ needs.release_preflight.outputs.staged_driver_workflow_revision }}", "must pass the verified workflow identity to the staged acceptance driver"),
        ])
        .or_else(|| {
            retry
                .has(r#"gh run download "$GITHUB_RUN_ID""#)
                .then(|| "must not bypass exact artifact enumeration with a name-only download".to_owned())
        })
        .or_else(|| (!staged_dispatches_match(retry))
            .then(|| "must invoke only the fixed Rust driver for each registered staged operation".to_owned()))
}

const STAGED_DISPATCH: &str = r#"'"$RUNNER_TEMP/staged-release-driver/debug/cockpit-ci-verify-release-helper" dispatch-staged"#;

const STAGED_PAIR: &str = r#"'"$RUNNER_TEMP/staged-release-driver/debug/cockpit-ci-verify-release-helper" run-staged-pair'"#;

fn staged_dispatches_match(job: Job<'_>) -> bool {
    let prefix = format!("run: {STAGED_DISPATCH} ");
    let pair = format!("run: {STAGED_PAIR}");
    let actual = job.lines().map(<[u8]>::trim_ascii).filter_map(|line| {
        if line == pair.as_bytes() {
            Some(b"pair".as_slice())
        } else {
            line.strip_prefix(prefix.as_bytes())
        }
    });
    actual.eq([
        b"upgrade resolve-pair'".as_slice(),
        b"install restore'",
        b"upgrade restore'",
        b"pair",
        b"install seal'",
        b"upgrade seal'",
    ])
}

#[cfg(test)]
mod tests {
    use super::{
        VERIFIED_SOURCE_REF, job, retry_failure, uses_execution_head_for_product,
        verified_build_inputs_failure,
    };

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
    fn verified_build_guard_checks_the_real_first_checkout_and_bound_artifacts() {
        let workflow = crate::workflow_version_policy::release_workflow_fixture();
        assert_eq!(verified_build_inputs_failure(workflow.as_bytes()), None);

        let moved = workflow.replacen(
            VERIFIED_SOURCE_REF,
            "          ref: ${{ github.event.inputs.to_tag }}",
            1,
        );
        assert!(verified_build_inputs_failure(moved.as_bytes()).is_some());

        let (_, aggregate) = workflow.split_once("\n  aggregate:\n").unwrap();
        let wrong_aggregate =
            aggregate.replacen(VERIFIED_SOURCE_REF, "          ref: ${{ github.ref }}", 1);
        let original = format!("\n  aggregate:\n{aggregate}");
        let replacement = format!("\n  aggregate:\n{wrong_aggregate}");
        assert!(
            verified_build_inputs_failure(workflow.replace(&original, &replacement).as_bytes())
                .is_some()
        );

        let lost_tree = workflow.replacen("VERIFIED_RELEASE_SOURCE_TREE:", "OTHER_TREE:", 1);
        assert!(verified_build_inputs_failure(lost_tree.as_bytes()).is_some());

        let no_seal = workflow.replacen("verify-build-source --target", "no-seal --target", 1);
        assert!(verified_build_inputs_failure(no_seal.as_bytes()).is_some());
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
    fn staged_source_is_selected_before_the_public_tag_exists() {
        let workflow = crate::workflow_version_policy::release_workflow_fixture();
        let before = super::PUBLIC_SOURCE;
        let staged = job(workflow.as_bytes(), "staged_adopter_acceptance");
        assert!(!staged.has(before));
        assert!(staged.has(VERIFIED_SOURCE_REF));
        assert!(job(workflow.as_bytes(), "adopter_acceptance").has(before));
        let staged_wrong = workflow.replacen(
            &format!("{VERIFIED_SOURCE_REF}\n          path: release-source\n          fetch-depth: 0\n          persist-credentials: false\n      - uses: dtolnay/rust-toolchain"),
            &format!("          {before}\n          path: release-source\n          fetch-depth: 0\n          persist-credentials: false\n      - uses: dtolnay/rust-toolchain"),
            1,
        );
        assert_ne!(staged_wrong, workflow);
        assert!(super::source_and_retry_failure(staged_wrong.as_bytes()).is_some());
    }

    #[test]
    fn native_contract_and_staged_runs_reject_wrong_source_or_candidate_inputs() {
        let workflow = crate::workflow_version_policy::release_workflow_fixture();
        assert_eq!(super::source_and_retry_failure(workflow.as_bytes()), None);
        let mutate = |step: &str, from: &str, to: &str| {
            let (before, rest) = workflow.split_once(step).unwrap();
            let (body, after) = rest.split_once("\n      - ").unwrap();
            assert_eq!(body.matches(from).count(), 1, "{step}");
            format!(
                "{before}{step}{}\n      - {after}",
                body.replacen(from, to, 1)
            )
        };
        let wrong_source = mutate(
            "      - name: Evaluate Rust Contract-aware quality gate\n",
            "EXPECTED_RELEASE_SOURCE: ${{ steps.bind_source_identity.outputs.source_revision }}",
            "EXPECTED_RELEASE_SOURCE: ${{ github.sha }}",
        );
        assert!(
            super::source_and_retry_failure(wrong_source.as_bytes())
                .is_some_and(|reason| reason.contains("Contract verification")),
            "a later correct source binding cannot authorize this Contract gate"
        );
        let wrong_checkout = workflow.replacen(
            "ref: ${{ steps.bind_source_identity.outputs.source_revision }}\n          path: release-source",
            "ref: ${{ github.sha }}\n          path: release-source",
            1,
        );
        assert_ne!(wrong_checkout, workflow);
        assert!(super::source_contract_binding_failure(wrong_checkout.as_bytes()).is_some());
        {
            let step = "      - name: Run staged installation and upgrade on the same runner\n";
            let wrong_candidate = mutate(
                step,
                "CANDIDATE_DIR: ${{ github.workspace }}/dist",
                "CANDIDATE_DIR: ${{ github.workspace }}/unrelated",
            );
            assert!(
                super::source_and_retry_failure(wrong_candidate.as_bytes())
                    .is_some_and(|reason| reason.contains("candidate artifact")),
                "the correct restore/seal bindings cannot authorize {step}"
            );
            assert!(
                super::super::acceptance_requirements::recovery_failure(wrong_candidate.as_bytes())
                    .is_some_and(|reason| reason.contains("candidate artifact"))
            );
        }
    }

    #[test]
    fn staged_driver_rejects_a_replaced_or_duplicate_operation() {
        let workflow = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../.github/workflows/release.yml"
        ));
        assert_eq!(
            retry_failure(job(workflow.as_bytes(), "staged_adopter_acceptance")),
            None
        );
        for mutation in [
            workflow.replacen(
                "dispatch-staged upgrade resolve-pair",
                "dispatch-staged upgrade seal",
                1,
            ),
            workflow.replacen(
                "dispatch-staged upgrade seal",
                "dispatch-staged install seal",
                1,
            ),
        ] {
            assert!(retry_failure(job(mutation.as_bytes(), "staged_adopter_acceptance")).is_some());
        }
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
