use super::{Node, parse};
use std::{borrow::Cow, collections::BTreeMap};

type Fields<'a> = BTreeMap<Cow<'a, str>, Node<'a>>;

const ENTRY: &str = "target/release/ai-cockpit __ci-quality-route run-hosted-gates";
const COVERAGE: &str =
    "target/release/ai-cockpit __ci-quality-route verify-workspace-coverage-receipt";
const SOURCE_READY: &str = "always() && !cancelled() && needs.route.result == 'success'";
const IMPACT_OUTCOME: &str = "needs.platform-impact.result == 'success'";

pub fn validate_linux_quality_fanout(workflow: &str) -> Result<(), String> {
    let root = parse(workflow)?;
    let jobs = field(root.map()?, "jobs")?.map()?;
    let job = field(jobs, "quality")?.map()?;
    if jobs.contains_key("linux-quality-workspace")
        || jobs.contains_key("linux-quality-complete")
        || text(job, "name")? != "quality"
        || text(job, "runs-on")?
            != crate::workflow_structure::workflow_profile::PROFILE
                .platform("x86_64-unknown-linux-gnu")
                .runner_image
                .as_str()
        || !field(job, "needs")?.seq().is_ok_and(|deps| {
            deps.iter()
                .map(Node::scalar)
                .eq([Ok("route"), Ok("platform-impact")])
        })
    {
        return Err(
            "Linux quality must use one required native runner after route and impact evidence"
                .into(),
        );
    }
    for (id, other) in jobs {
        if id == "quality" {
            continue;
        }
        let other = other.map()?;
        if text(other, "name") == Ok("quality")
            || other.get("steps").is_some_and(|steps| {
                steps.seq().is_ok_and(|steps| {
                    steps
                        .iter()
                        .any(|step| step.map().is_ok_and(|step| text(step, "run") == Ok(ENTRY)))
                })
            })
        {
            return Err(
                "Linux quality may not allocate a second runner for the owned gate entry".into(),
            );
        }
    }
    if text(job, "if")? != SOURCE_READY
        || job.contains_key("continue-on-error")
        || job.contains_key("strategy")
    {
        return Err(
            "Linux quality must run on eligible routes even when platform impact is unavailable"
                .into(),
        );
    }
    let permissions = field(job, "permissions")?.map()?;
    if permissions.len() != 1 || text(permissions, "contents")? != "read" {
        return Err("Linux quality must use read-only contents permissions".into());
    }
    let impact = named_step(job, "Download hosted tested-source impact")?;
    let input = field(impact.1, "with")?.map()?;
    if text(impact.1, "if")? != IMPACT_OUTCOME
        || text(impact.1, "continue-on-error")? != "true"
        || text(impact.1, "uses")?
            != crate::action_runtime_policy::approved_action_reference("actions/download-artifact")
                .expect("registered download action")
        || input.len() != 3
        || text(input, "name")? != "ci-tested-impact-${{ github.run_attempt }}"
        || text(input, "path")? != "target"
        || text(input, "digest-mismatch")? != "error"
    {
        return Err("Linux quality must use exact-attempt impact evidence or full fallback".into());
    }
    let (gate_index, gate) = named_step(job, "run repository gates exactly once")?;
    let (coverage_index, coverage) = named_step(job, "verify workspace package coverage receipt")?;
    let gate_env = field(gate, "env")?.map()?;
    let coverage_env = field(coverage, "env")?.map()?;
    if impact.0 >= gate_index
        || gate_index >= coverage_index
        || text(gate, "id")? != "quality_repository_gates"
        || text(gate, "run")? != ENTRY
        || gate_env.contains_key("AI_COCKPIT_LINUX_QUALITY_LANE")
        || gate.contains_key("if")
        || gate.contains_key("continue-on-error")
    {
        return Err(
            "Linux quality must execute its owned gates once before canonical workspace coverage"
                .into(),
        );
    }
    if text(coverage, "run")? != COVERAGE {
        return Err("workspace package coverage must use the Rust receipt file check".into());
    }
    if text(coverage, "id")? != "workspace_coverage" || coverage.contains_key("if") {
        return Err(
            "workspace package coverage must check actual selection after successful execution"
                .into(),
        );
    }
    if text(coverage_env, "ROUTE_RECEIPT_DIGEST_FROM_PLAN")?
        != "${{ needs.route.outputs.route_receipt_digest }}"
    {
        return Err("workspace package coverage must verify the bound gate plan".into());
    }
    if coverage.contains_key("continue-on-error") {
        return Err("workspace package coverage receipt failure must fail the quality job".into());
    }
    let (gate_count, coverage_count) = field(job, "steps")?.seq()?.iter().try_fold(
        (0, 0),
        |(gates, coverages), step| -> Result<_, String> {
            let step = step.map()?;
            Ok((
                gates + usize::from(text(step, "run") == Ok(ENTRY)),
                coverages + usize::from(text(step, "run") == Ok(COVERAGE)),
            ))
        },
    )?;
    if gate_count != 1 || coverage_count != 1 {
        return Err(
            "Linux quality requires exactly one execution and native coverage check".into(),
        );
    }
    Ok(())
}

fn field<'a, 's>(fields: &'a Fields<'s>, name: &str) -> Result<&'a Node<'s>, String> {
    fields
        .get(name)
        .ok_or_else(|| format!("missing Linux quality field {name}"))
}

fn text<'a>(fields: &'a Fields<'_>, name: &str) -> Result<&'a str, String> {
    field(fields, name)?.scalar()
}

fn named_step<'a, 's>(job: &'a Fields<'s>, name: &str) -> Result<(usize, &'a Fields<'s>), String> {
    super::step_selection::unique_step(
        field(job, "steps")?.seq()?,
        |step| Ok(text(step, "name") == Ok(name)),
        || format!("missing Linux quality step {name}"),
        || format!("duplicate Linux quality step {name}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow_structure::test_fixtures::replace;

    #[test]
    fn linux_quality_checks_live_graph_and_refuses_missing_or_same_role_lanes() {
        let workflow = include_str!("../../../../.github/workflows/ci.yml");
        validate_linux_quality_fanout(workflow).unwrap();
        for (before, after) in [
            ("    name: quality", "    name: Linux repository gates"),
            (
                "name: quality\n    needs: [route, platform-impact]",
                "name: quality\n    needs: route",
            ),
            (
                "run repository gates exactly once\n        id:",
                "run repository gates exactly once\n        if: false\n        id:",
            ),
            (
                "verify workspace package coverage receipt\n        id:",
                "verify workspace package coverage receipt\n        if: false\n        id:",
            ),
            (
                "name: ci-tested-impact-${{ github.run_attempt }}\n          path: target\n",
                "name: ci-tested-impact-${{ github.run_attempt }}\n          run-id: 12345\n          path: target\n",
            ),
            (
                "    name: quality",
                "    name: quality\n    continue-on-error: true",
            ),
            (
                "\n  windows-runtime-suites:",
                "\n  linux-quality-complete:\n    runs-on: ubuntu-24.04\n  windows-runtime-suites:",
            ),
            (
                "\n  windows-runtime-suites:",
                "\n  hidden-linux-runner:\n    runs-on: ubuntu-24.04\n    steps:\n      - run: target/release/ai-cockpit __ci-quality-route run-hosted-gates\n  windows-runtime-suites:",
            ),
        ] {
            assert!(
                validate_linux_quality_fanout(&replace(workflow, before, after)).is_err(),
                "{before}"
            );
        }
    }
}
