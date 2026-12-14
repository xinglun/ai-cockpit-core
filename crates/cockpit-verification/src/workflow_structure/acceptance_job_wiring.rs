use super::{Node, parse};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

type Fields<'a> = BTreeMap<Cow<'a, str>, Node<'a>>;

const NON_DRAFT_DEVELOPMENT: &str = "github.event_name != 'workflow_dispatch' && (github.event_name != 'pull_request' || !github.event.pull_request.draft || github.event.pull_request.base.ref != 'main')";
const ROUTE_SUCCESS: &str = "needs.route.result == 'success'";
const WINDOWS_SELECTION: &str = r#"needs.platform-impact.result == 'success' && needs.platform-impact.outputs.windows || '["boundaries","repository-library-lifecycle","repository-library-remaining"]'"#;
const WINDOWS_CONDITION: &str = "!cancelled() && needs.route.result == 'success' && (needs.platform-impact.result != 'success' || needs.platform-impact.outputs.windows_any != 'false')";
const TOOLS_SOURCE: &str = "Checkout immutable Windows aggregate workflow tools";
const COMPILE_TOOLS: &str = "Compile native Windows aggregate workflow tools";
const REQUIRE_SUITES: &str = "Require all Windows suite jobs to succeed";
const VERIFY_RECEIPTS: &str = "Verify complete same-run Windows suite receipts";
const DEVELOPMENT_STEP: &str = "Execute bounded development check (not full CI)";

fn field<'a, 's>(fields: &'a Fields<'s>, name: &str) -> Result<&'a Node<'s>, String> {
    fields
        .get(name)
        .ok_or_else(|| format!("missing required workflow field {name}"))
}

fn text<'a>(fields: &'a Fields<'_>, name: &str) -> Result<&'a str, String> {
    field(fields, name)?.scalar()
}

fn mapping<'a, 's>(fields: &'a Fields<'s>, name: &str) -> Result<&'a Fields<'s>, String> {
    field(fields, name)?.map()
}

fn mapping_path<'a, 's>(
    mut fields: &'a Fields<'s>,
    names: &[&str],
) -> Result<&'a Fields<'s>, String> {
    for &name in names {
        fields = mapping(fields, name)?;
    }
    Ok(fields)
}

fn canonical_expression(value: &str) -> String {
    let value = value.trim();
    let value = value
        .strip_prefix("${{")
        .and_then(|value| value.strip_suffix("}}"))
        .unwrap_or(value);
    let mut result = String::new();
    let mut quoted = false;
    let mut pending_space = false;
    for character in value.chars() {
        if !quoted && character.is_whitespace() {
            pending_space = true;
            continue;
        }
        if pending_space
            && character.is_ascii_alphanumeric()
            && result.ends_with(|last: char| last.is_ascii_alphanumeric())
        {
            result.push(' ');
        }
        pending_space = false;
        result.push(character);
        if character == '\'' {
            quoted = !quoted;
        }
    }
    result
}

fn expression(fields: &Fields<'_>, name: &str, expected: &str) -> Result<(), String> {
    if canonical_expression(text(fields, name)?) != canonical_expression(expected) {
        return Err(format!("workflow expression differs at {name}"));
    }
    Ok(())
}

fn needs(fields: &Fields<'_>, expected: &[&str]) -> Result<(), String> {
    let value = field(fields, "needs")?;
    let items = match value {
        Node::Scalar(_, _) => vec![value.scalar()?],
        _ => value
            .seq()?
            .iter()
            .map(Node::scalar)
            .collect::<Result<Vec<_>, _>>()?,
    };
    let unique = items.iter().copied().collect::<BTreeSet<_>>();
    if unique.len() != items.len() || unique != expected.iter().copied().collect() {
        return Err("workflow dependencies differ".into());
    }
    Ok(())
}

fn step_named<'a, 's>(job: &'a Fields<'s>, name: &str) -> Result<(usize, &'a Fields<'s>), String> {
    let mut found = None;
    for (index, step) in field(job, "steps")?.seq()?.iter().enumerate() {
        let fields = step.map()?;
        if fields.get("name").map(Node::scalar).transpose()? == Some(name)
            && found.replace((index, fields)).is_some()
        {
            return Err(format!("duplicate workflow step: {name}"));
        }
    }
    found.ok_or_else(|| format!("missing workflow step: {name}"))
}

fn exact(fields: &Fields<'_>, name: &str, expected: &str) -> Result<(), String> {
    if text(fields, name)?.trim() != expected {
        return Err(format!("workflow value differs at {name}"));
    }
    Ok(())
}

fn must_run(step: &Fields<'_>) -> Result<(), String> {
    if step.contains_key("if") || step.contains_key("continue-on-error") {
        return Err("required acceptance command can be skipped or failures ignored".into());
    }
    Ok(())
}

pub fn validate_acceptance_job_wiring(source: &str) -> Result<(), String> {
    let root = parse(source)?;
    let jobs = mapping(root.map()?, "jobs")?;
    expression(mapping(jobs, "route")?, "if", NON_DRAFT_DEVELOPMENT)
        .map_err(|error| format!("quality route event filter: {error}"))?;
    let platform = mapping(jobs, "platform-impact")?;
    needs(platform, &["route"])?;
    expression(platform, "if", ROUTE_SUCCESS)?;
    let outputs = mapping(platform, "outputs")?;
    expression(outputs, "windows", "steps.select.outputs.windows")?;
    expression(outputs, "windows_any", "steps.select.outputs.windows_any")?;

    let (source_pos, source_step) =
        step_named(platform, "Checkout immutable platform impact controller")?;
    let (download_pos, download) = step_named(platform, "Download exact platform route evidence")?;
    let (compile_pos, compile) = step_named(platform, "Compile trusted platform selection binder")?;
    let (record_pos, record) =
        step_named(platform, "Record the exact hosted tested-source impact")?;
    let (upload_pos, upload) = step_named(platform, "Upload hosted tested-source impact")?;
    let (select_pos, selector) =
        step_named(platform, "Verify tested impact and select platform suites")?;
    if !(source_pos < compile_pos
        && download_pos < compile_pos
        && compile_pos < record_pos
        && record_pos < upload_pos
        && upload_pos < select_pos)
        || [source_step, download, compile, record, upload, selector]
            .iter()
            .any(|step| step.contains_key("continue-on-error"))
    {
        return Err("exact tested impact needs immutable compilation, publication and verification in order".into());
    }
    exact(source_step, "id", "platform_controller")?;
    exact(
        source_step,
        "uses",
        "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
    )?;
    must_run(source_step)?;
    let source = mapping(source_step, "with")?;
    expression(source, "ref", "github.workflow_sha")?;
    exact(source, "path", "target/platform-controller-source")?;
    exact(source, "persist-credentials", "false")?;
    exact(download, "id", "platform_route")?;
    exact(
        download,
        "uses",
        "actions/download-artifact@3e5f45b2cfb9172054b4087a40e8e0b5a5461e7c",
    )?;
    must_run(download)?;
    let artifact = mapping(download, "with")?;
    if artifact.len() != 3 {
        return Err(
            "platform route download must be restricted to this run's exact artifact".into(),
        );
    }
    exact(artifact, "name", "ci-gate-plan-tool")?;
    exact(artifact, "path", "target")?;
    exact(artifact, "digest-mismatch", "error")?;
    exact(compile, "id", "platform_binder")?;
    expression(
        compile,
        "if",
        "steps.platform_controller.outputs.commit == github.workflow_sha && steps.platform_route.outcome == 'success'",
    )?;
    expression(compile, "working-directory", "runner.temp")?;
    exact(
        compile,
        "run",
        r#"cargo build --quiet --locked --manifest-path "$GITHUB_WORKSPACE/target/platform-controller-source/tests/ci/gate-plan-artifact/Cargo.toml" --bin cockpit-ci-revision-binding --target-dir "$RUNNER_TEMP/platform-tools""#,
    )?;
    exact(record, "id", "platform_impact_record")?;
    expression(record, "if", "steps.platform_binder.outcome == 'success'")?;
    exact(
        record,
        "run",
        r#""$RUNNER_TEMP/platform-tools/debug/cockpit-ci-revision-binding" --record-tested-impact"#,
    )?;
    exact(upload, "id", "platform_impact_upload")?;
    expression(
        upload,
        "if",
        "steps.platform_impact_record.outcome == 'success'",
    )?;
    exact(
        upload,
        "uses",
        "actions/upload-artifact@043fb46d1a93c77aae656e7c1c64a875d1fc6a0a",
    )?;
    let uploaded = mapping(upload, "with")?;
    if uploaded.len() != 4 {
        return Err(
            "tested impact publication may not replace or expand the current-attempt artifact"
                .into(),
        );
    }
    exact(uploaded, "retention-days", "7")?;
    exact(
        uploaded,
        "name",
        "ci-tested-impact-${{ github.run_attempt }}",
    )?;
    exact(uploaded, "path", "target/ci-tested-impact.json")?;
    exact(uploaded, "if-no-files-found", "error")?;
    exact(selector, "id", "select")?;
    expression(
        selector,
        "if",
        "steps.platform_impact_upload.outcome == 'success'",
    )?;
    exact(
        selector,
        "run",
        r#""$RUNNER_TEMP/platform-tools/debug/cockpit-ci-revision-binding" --select-platform-impact"#,
    )?;
    for command in [record, selector] {
        expression(command, "working-directory", "runner.temp")?;
        for (name, expected) in [
            ("EVENT_NAME", "github.event_name"),
            ("PR_HEAD_SHA", "github.event.pull_request.head.sha"),
            ("PR_BASE_SHA", "github.event.pull_request.base.sha"),
            ("CI_QUALITY_EVENT_PATH", "github.event_path"),
        ] {
            expression(mapping(command, "env")?, name, expected)?;
        }
    }

    let suites = mapping(jobs, "windows-runtime-suites")?;
    needs(suites, &["route", "platform-impact"])?;
    expression(suites, "if", WINDOWS_CONDITION)?;
    expression(
        mapping_path(suites, &["strategy", "matrix"])?,
        "suite",
        &format!("fromJSON({WINDOWS_SELECTION})"),
    )?;

    let windows = mapping(jobs, "windows-runtime")?;
    needs(
        windows,
        &["route", "platform-impact", "windows-runtime-suites"],
    )?;
    expression(
        windows,
        "if",
        &format!("always() && {NON_DRAFT_DEVELOPMENT}"),
    )?;
    expression(
        mapping(windows, "env")?,
        "WINDOWS_SELECTED_SUITES",
        WINDOWS_SELECTION,
    )?;

    let (checkout_index, checkout) = step_named(windows, TOOLS_SOURCE)?;
    must_run(checkout)?;
    exact(checkout, "id", "windows_aggregate_workflow_source")?;
    if !text(checkout, "uses")?.starts_with("actions/checkout@") {
        return Err("Windows aggregate must check out the immutable workflow source".into());
    }
    let checkout_with = mapping(checkout, "with")?;
    expression(checkout_with, "ref", "github.workflow_sha")?;
    exact(checkout_with, "path", "windows-aggregate-source")?;
    exact(checkout_with, "persist-credentials", "false")?;

    let (compile_index, compile) = step_named(windows, COMPILE_TOOLS)?;
    expression(
        compile,
        "if",
        "steps.windows_aggregate_workflow_source.outputs.commit == github.workflow_sha",
    )?;
    if compile.contains_key("continue-on-error") {
        return Err("Windows aggregate compilation failures must not be ignored".into());
    }
    exact(
        compile,
        "run",
        r#"rustc --edition=2024 -D warnings "$GITHUB_WORKSPACE/windows-aggregate-source/tests/ci/workflow-tools.rs" -o "$RUNNER_TEMP/ci-workflow-tools""#,
    )?;

    let (require_index, require) = step_named(windows, REQUIRE_SUITES)?;
    must_run(require)?;
    exact(
        require,
        "run",
        r#""$RUNNER_TEMP/ci-workflow-tools" windows-check-result"#,
    )?;
    expression(
        mapping(require, "env")?,
        "SUITES_RESULT",
        "needs.windows-runtime-suites.result",
    )?;

    let (verify_index, verify) = step_named(windows, VERIFY_RECEIPTS)?;
    must_run(verify)?;
    exact(
        verify,
        "run",
        r#""$RUNNER_TEMP/ci-workflow-tools" windows-aggregate"#,
    )?;
    let env = mapping(verify, "env")?;
    for (name, expected) in [
        ("SUITES_RESULT", "needs.windows-runtime-suites.result"),
        ("EVENT_NAME", "github.event_name"),
        ("PR_HEAD_SHA", "github.event.pull_request.head.sha"),
        ("PR_BASE_SHA", "github.event.pull_request.base.sha"),
    ] {
        expression(env, name, expected)?;
    }
    if !(checkout_index < compile_index
        && compile_index < require_index
        && require_index < verify_index)
    {
        return Err(
            "Windows aggregate must validate suite result before complete same-run receipts".into(),
        );
    }
    for (suite, step) in [
        ("boundaries", "Download exact Windows boundaries receipts"),
        (
            "repository-library-lifecycle",
            "Download exact Windows repository-library-lifecycle receipts",
        ),
        (
            "repository-library-remaining",
            "Download exact Windows repository-library-remaining receipts",
        ),
    ] {
        let (index, download) = step_named(windows, step)?;
        if index <= require_index
            || index >= verify_index
            || download.contains_key("continue-on-error")
        {
            return Err(format!(
                "Windows {suite} receipts must be fetched after suite success and before verification"
            ));
        }
        expression(
            download,
            "if",
            &format!("contains(fromJSON(env.WINDOWS_SELECTED_SUITES), '{suite}')"),
        )?;
        if !text(download, "uses")?.starts_with("actions/download-artifact@") {
            return Err(format!(
                "Windows {suite} receipts must use hosted artifact download"
            ));
        }
        let with = mapping(download, "with")?;
        exact(
            with,
            "name",
            &format!("ci-revision-binding-windows-{suite}-${{{{ github.run_attempt }}}}"),
        )?;
        exact(
            with,
            "path",
            &format!("${{{{ runner.temp }}}}/target/windows-results/{suite}"),
        )?;
        exact(with, "skip-decompress", "true")?;
        exact(with, "digest-mismatch", "error")?;
        if with.len() != 4 {
            return Err(format!(
                "Windows {suite} download accepts only exact same-run inputs"
            ));
        }
    }
    validate_development_step(jobs)?;
    Ok(())
}

fn validate_development_step(jobs: &Fields<'_>) -> Result<(), String> {
    let job = mapping(jobs, "development-check")?;
    let (_, step) = step_named(job, DEVELOPMENT_STEP)?;
    expression(
        step,
        "if",
        "github.event_name == 'pull_request' || inputs.development_check == 'impact'",
    )?;
    exact(step, "shell", "bash")?;
    if step.contains_key("continue-on-error") {
        return Err("bounded development gate cannot ignore failures".into());
    }
    let expected = concat!(
        r#"exec "$GITHUB_WORKSPACE/$IMPACT_RUNTIME" __development-impact "#,
        r#"--repo "$GITHUB_WORKSPACE" --base "$DEVELOPMENT_BASE" "#,
        r#"--manifest "$GITHUB_WORKSPACE/tests/ci/repository_gate_manifest.json" "#,
        r#"--binary "$GITHUB_WORKSPACE/$IMPACT_RUNTIME" --expected-head "$EXPECTED_SHA" "#,
        r#"--gate-timeout-seconds 900 "#,
        r#"--output-dir "$GITHUB_WORKSPACE/target/development-impact-${GITHUB_RUN_ID}-${GITHUB_RUN_ATTEMPT}" "#,
        r#"--result "$RESULT_PATH""#,
    );
    if !text(step, "run")?
        .split_whitespace()
        .eq(expected.split_whitespace())
    {
        return Err(
            "development gate must use the exact bound Rust __development-impact dispatcher".into(),
        );
    }
    let env = mapping(step, "env")?;
    expression(
        env,
        "DEVELOPMENT_BASE",
        "github.event_name == 'pull_request' && github.event.pull_request.base.sha || 'origin/main'",
    )?;
    expression(env, "EXPECTED_SHA", "github.sha")?;

    let (_, package) = step_named(
        job,
        "Execute the selected bounded development package check",
    )?;
    expression(
        package,
        "if",
        "github.event_name == 'workflow_dispatch' && inputs.development_check != 'impact'",
    )?;
    exact(
        package,
        "run",
        r#""$DEVELOPMENT_DISPATCHER" --verify-workflow-source"#,
    )?;
    if package.contains_key("continue-on-error") {
        return Err("bounded package gate cannot ignore failures".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::test_fixtures::{pattern, replace};
    use super::*;

    const CURRENT: &str = include_str!("../../../../.github/workflows/ci.yml");

    fn ci_line_endings() -> [String; 2] {
        let lf = CURRENT.replace("\r\n", "\n");
        let crlf = lf.replace('\n', "\r\n");
        [lf, crlf]
    }

    #[test]
    fn current_guard_accepts_equivalent_scalar_and_folded_yaml_spelling() {
        for current in ci_line_endings() {
            validate_acceptance_job_wiring(&current).unwrap();
            let old_style = format!("    if: always() && {NON_DRAFT_DEVELOPMENT}");
            let folded = format!("    if: >-\n      always() &&\n      {NON_DRAFT_DEVELOPMENT}");
            let changed = replace(&current, &old_style, &folded);
            validate_acceptance_job_wiring(&changed).unwrap();
        }
    }

    #[test]
    fn misplaced_markers_or_unbound_windows_commands_cannot_certify_acceptance() {
        for current in ci_line_endings() {
            check_misplaced_markers(&current);
        }
    }

    fn check_misplaced_markers(current: &str) {
        for (step, field) in [
            (REQUIRE_SUITES, "continue-on-error: true"),
            (VERIFY_RECEIPTS, "if: false"),
        ] {
            let anchor = format!("      - name: {step}\n");
            assert_eq!(
                current.matches(pattern(current, &anchor).as_ref()).count(),
                1,
                "fixture must identify exactly one workflow step: {step}"
            );
            let input = replace(current, &anchor, &format!("{anchor}        {field}\n"));
            assert_eq!(
                validate_acceptance_job_wiring(&input).unwrap_err(),
                "required acceptance command can be skipped or failures ignored",
                "{step}: {field}"
            );
        }
        let windows_guard = format!("    if: always() && {NON_DRAFT_DEVELOPMENT}\n");
        assert_eq!(
            current
                .matches(pattern(current, &windows_guard).as_ref())
                .count(),
            1,
            "fixture must identify exactly one Windows aggregate condition"
        );
        for rejected in [
            format!("    if: false && {NON_DRAFT_DEVELOPMENT}\n"),
            format!("    if: always() || {NON_DRAFT_DEVELOPMENT}\n"),
        ] {
            assert_eq!(
                validate_acceptance_job_wiring(&replace(current, &windows_guard, &rejected))
                    .unwrap_err(),
                "workflow expression differs at if",
                "{rejected}"
            );
        }
        for (old, changed) in [
            (
                "    needs: [route, platform-impact, windows-runtime-suites]",
                "    needs: [route, windows-runtime-suites]",
            ),
            (
                "      WINDOWS_SELECTED_SUITES: ${{ needs.platform-impact.result == 'success' && needs.platform-impact.outputs.windows || '[\"boundaries\",\"repository-library-lifecycle\",\"repository-library-remaining\"]' }}",
                "      WINDOWS_SELECTED_SUITES: '[]'",
            ),
            ("windows-check-result'\n", "windows-check-result || true'\n"),
            ("windows-aggregate'\n", "windows-aggregate || true'\n"),
            (
                "ref: ${{ github.workflow_sha }}\n          path: target/platform-controller-source",
                "ref: ${{ github.sha }}\n          path: target/platform-controller-source",
            ),
            (
                "if: steps.platform_impact_upload.outcome == 'success'",
                "if: steps.platform_binder.outcome == 'success'",
            ),
            ("--record-tested-impact'\n", "--verify-tested-impact'\n"),
            (
                "name: ci-tested-impact-${{ github.run_attempt }}\n          path: target/ci-tested-impact.json",
                "name: ci-tested-impact-${{ github.run_attempt }}\n          path: target/foreign.json",
            ),
            (
                "name: ci-tested-impact-${{ github.run_attempt }}\n          path: target/ci-tested-impact.json",
                "name: ci-tested-impact-${{ github.run_attempt }}\n          overwrite: true\n          path: target/ci-tested-impact.json",
            ),
            (
                "--select-platform-impact'\n",
                "--unverified-platform-impact'\n",
            ),
            (
                r#"exec "$GITHUB_WORKSPACE/$IMPACT_RUNTIME" __development-impact"#,
                r#"echo "$GITHUB_WORKSPACE/$IMPACT_RUNTIME" __development-impact"#,
            ),
            (
                r#"--binary "$GITHUB_WORKSPACE/$IMPACT_RUNTIME" --expected-head "$EXPECTED_SHA""#,
                r#"--binary "$GITHUB_WORKSPACE/$IMPACT_RUNTIME" --expected-head "$PR_BASE_SHA""#,
            ),
            (
                "--verify-workflow-source'\n",
                "--verify-workflow-source || true'\n",
            ),
        ] {
            let input = replace(current, old, changed);
            assert!(
                validate_acceptance_job_wiring(&input).is_err(),
                "{old} -> {changed}"
            );
        }
        let unrelated_comment = format!(
            "{}{}",
            replace(current, "windows-check-result'\n", "no-op'\n"),
            pattern(
                current,
                "\n# actual safety cannot be claimed by a marker: windows-check-result\n"
            )
        );
        assert!(validate_acceptance_job_wiring(&unrelated_comment).is_err());
    }
}
