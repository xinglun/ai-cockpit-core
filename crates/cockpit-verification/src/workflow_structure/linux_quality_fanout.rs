use super::{Node, parse};
use std::{borrow::Cow, collections::BTreeMap};

type Fields<'a> = BTreeMap<Cow<'a, str>, Node<'a>>;

const ENTRY: &str = "target/release/ai-cockpit __ci-quality-route run-hosted-gates";
const WORKSPACE: &str = "linux-quality-workspace";
const COMPLETION: &str = "linux-quality-complete";
const CONFIRM: &str = "Reject incomplete or inconsistent Linux quality lanes";
const FAILURE_GUARD: &str = "needs.quality.result != 'success' || (github.event_name == 'pull_request' && (needs.linux-quality-workspace.result != 'success' || needs.quality.outputs.lane != needs.linux-quality-workspace.outputs.lane || needs.quality.outputs.split != needs.linux-quality-workspace.outputs.split || (needs.quality.outputs.lane == 'ordinary' && needs.quality.outputs.split != 'true' && needs.quality.outputs.split != 'false'))) || (github.event_name == 'push' && needs.linux-quality-workspace.result != 'skipped')";
const SOURCE_READY: &str = "always() && !cancelled() && needs.route.result == 'success'";
const WORKSPACE_READY: &str =
    "!cancelled() && github.event_name == 'pull_request' && needs.route.result == 'success'";
const ORDINARY_ROLE: &str = "steps.quality_route.outputs.lane == 'ordinary'";
const ADMITTED_SPLIT: &str = "needs.quality.outputs.split == 'true'";

pub(super) fn is_linux_quality_rejection(job: &str, id: &str, run: &str) -> bool {
    job == COMPLETION && id == "require_linux_quality_lanes" && run.trim() == "/usr/bin/false"
}

pub fn validate_linux_quality_fanout(workflow: &str) -> Result<(), String> {
    let root = parse(workflow)?;
    let jobs = field(root.map()?, "jobs")?.map()?;
    let main = field(jobs, "quality")?.map()?;
    let workspace = field(jobs, WORKSPACE)?.map()?;
    let completion = field(jobs, COMPLETION)?.map()?;
    for lane in [main, workspace] {
        let dependencies = field(lane, "needs").and_then(Node::seq).and_then(|values| {
            values
                .iter()
                .map(Node::scalar)
                .collect::<Result<Vec<_>, _>>()
        });
        require(
            text(lane, "runs-on")? == "ubuntu-24.04"
                && dependencies.is_ok_and(|items| items == ["route", "platform-impact"]),
            "Linux gate and workspace lanes must use separate native runners after route and impact evidence",
        )?;
    }
    for (job, step, condition, optional) in [
        (
            main,
            "Download hosted tested-source impact",
            "needs.platform-impact.result == 'success'",
            true,
        ),
        (
            workspace,
            "Download exact tested-source impact",
            "needs.platform-impact.result == 'success'",
            true,
        ),
        (
            completion,
            "Download exact tested-source impact",
            ADMITTED_SPLIT,
            false,
        ),
    ] {
        let download = named_step(job, step)?;
        let data = field(download, "with")?.map()?;
        let failure_matches = if optional {
            text(download, "continue-on-error")? == "true"
        } else {
            !download.contains_key("continue-on-error")
        };
        require(
            same_expression(text(download, "if")?, condition)
                && failure_matches
                && text(download, "uses")?
                    == "actions/download-artifact@3e5f45b2cfb9172054b4087a40e8e0b5a5461e7c"
                && data.len() == 3
                && text(data, "name")? == "ci-tested-impact-${{ github.run_attempt }}"
                && text(data, "path")? == "target"
                && text(data, "digest-mismatch")? == "error",
            "Linux lanes must use exact-attempt impact evidence or full fallback",
        )?;
    }
    let parents = field(completion, "needs")?
        .seq()?
        .iter()
        .map(Node::scalar)
        .collect::<Result<Vec<_>, _>>()?;
    require(
        text(completion, "name")? == "quality" && parents == ["route", "quality", WORKSPACE],
        "required Linux quality check must join both independently scheduled lanes",
    )?;
    require(
        same_expression(text(main, "if")?, SOURCE_READY)
            && same_expression(text(workspace, "if")?, WORKSPACE_READY)
            && same_expression(text(completion, "if")?, SOURCE_READY)
            && [main, workspace, completion]
                .iter()
                .all(|job| !job.contains_key("continue-on-error")),
        "Linux quality jobs must remain mandatory for their admitted routes",
    )?;
    for job in [main, workspace, completion] {
        let permissions = field(job, "permissions")?.map()?;
        require(
            permissions.len() == 1 && text(permissions, "contents")? == "read",
            "Linux quality lanes must use read-only contents permissions",
        )?;
    }
    let guard = named_step(completion, CONFIRM)?;
    require(
        same_expression(text(guard, "if")?, FAILURE_GUARD)
            && is_linux_quality_rejection(COMPLETION, text(guard, "id")?, text(guard, "run")?)
            && !guard.contains_key("continue-on-error")
            && steps(completion)?
                .first()
                .is_some_and(|step| text(step, "name") == Ok(CONFIRM)),
        "Linux quality cannot treat missing or disagreeing lanes as success",
    )?;
    for name in [
        "Download exact Linux repository gate partition",
        "Download exact Linux workspace partition",
        "Verify canonical Linux workspace coverage",
        "Retain canonical Linux gate receipts",
    ] {
        let step = named_step(completion, name)?;
        require(
            same_expression(text(step, "if")?, ADMITTED_SPLIT)
                && !step.contains_key("continue-on-error"),
            "Linux quality must not bypass the split artifact or canonical coverage barrier",
        )?;
    }
    for (lane, role) in [
        (main, "main"),
        (workspace, "workspace"),
        (completion, "join"),
    ] {
        let dispatch = steps(lane)?
            .into_iter()
            .filter(|step| text(step, "run") == Ok(ENTRY))
            .collect::<Vec<_>>();
        let [dispatch] = dispatch.as_slice() else {
            return Err(format!(
                "Linux quality {role} lacks exactly one native dispatcher"
            ));
        };
        let selected = text(
            field(dispatch, "env")?.map()?,
            "AI_COCKPIT_LINUX_QUALITY_LANE",
        )?;
        require(
            if role == "main" {
                selected
                    == "${{ github.event_name == 'pull_request' && steps.quality_route.outputs.lane == 'ordinary' && 'main' || '' }}"
            } else {
                selected == role
            },
            "Linux quality dispatcher must preserve its fixed producer or join role",
        )?;
        require(
            !dispatch.contains_key("continue-on-error")
                && match role {
                    "main" => !dispatch.contains_key("if"),
                    "workspace" => same_expression(text(dispatch, "if")?, ORDINARY_ROLE),
                    "join" => same_expression(text(dispatch, "if")?, ADMITTED_SPLIT),
                    _ => false,
                },
            "Linux quality native execution must not be optional or silently skipped",
        )?;
        if role != "join" {
            require(
                text(dispatch, "timeout-minutes")?
                    .parse::<u16>()
                    .is_ok_and(|limit| limit > 0 && limit <= 45),
                "Linux quality lane exceeded its existing bounded deadline",
            )?;
        }
    }
    Ok(())
}

fn same_expression(actual: &str, expected: &str) -> bool {
    actual
        .split_ascii_whitespace()
        .eq(expected.split_ascii_whitespace())
}

fn field<'a, 's>(fields: &'a Fields<'s>, key: &str) -> Result<&'a Node<'s>, String> {
    fields
        .get(key)
        .ok_or_else(|| format!("Linux quality workflow misses {key}"))
}

fn text<'a>(fields: &'a Fields<'_>, key: &str) -> Result<&'a str, String> {
    field(fields, key)?.scalar()
}

fn steps<'a, 's>(job: &'a Fields<'s>) -> Result<Vec<&'a Fields<'s>>, String> {
    field(job, "steps")?.seq()?.iter().map(Node::map).collect()
}

fn named_step<'a, 's>(job: &'a Fields<'s>, name: &str) -> Result<&'a Fields<'s>, String> {
    steps(job)?
        .into_iter()
        .find(|step| text(step, "name") == Ok(name))
        .ok_or_else(|| format!("Linux quality workflow misses step {name}"))
}

fn require(valid: bool, message: &str) -> Result<(), String> {
    if valid { Ok(()) } else { Err(message.into()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow_structure::test_fixtures::replace;

    #[test]
    fn linux_quality_checks_live_graph_and_refuses_missing_or_same_role_lanes() {
        let lf = include_str!("../../../../.github/workflows/ci.yml").replace("\r\n", "\n");
        let crlf = lf.replace('\n', "\r\n");
        for workflow in [&lf, &crlf] {
            check_quality_workflow_mutations(workflow);
        }
    }

    fn check_quality_workflow_mutations(workflow: &str) {
        validate_linux_quality_fanout(workflow).unwrap();
        let suppressed_guard = format!("({FAILURE_GUARD}) && false");
        assert!(
            validate_linux_quality_fanout(&replace(workflow, FAILURE_GUARD, &suppressed_guard))
                .is_err()
        );
        assert!(is_linux_quality_rejection(
            COMPLETION,
            "require_linux_quality_lanes",
            "/usr/bin/false"
        ));
        assert!(!is_linux_quality_rejection(
            COMPLETION,
            "other",
            "/usr/bin/false"
        ));
        assert!(!is_linux_quality_rejection(
            "other",
            "require_linux_quality_lanes",
            "/usr/bin/false"
        ));
        assert!(!is_linux_quality_rejection(
            COMPLETION,
            "require_linux_quality_lanes",
            "/usr/bin/false --extra"
        ));
        for (before, after) in [
            (
                "      - name: Reject incomplete or inconsistent Linux quality lanes
        if: ",
                "      - name: Reject incomplete or inconsistent Linux quality lanes
        continue-on-error: true
        if: ",
            ),
            (
                "    name: Linux workspace tests",
                "    name: Linux workspace tests
    continue-on-error: true",
            ),
            (
                "      - name: Join only complete exact-candidate Linux quality partitions
        if: needs.quality.outputs.split == 'true'",
                "      - name: Join only complete exact-candidate Linux quality partitions
        if: false",
            ),
            (
                "needs: [route, quality, linux-quality-workspace]",
                "needs: [route, quality]",
            ),
            (
                "AI_COCKPIT_LINUX_QUALITY_LANE: workspace",
                "AI_COCKPIT_LINUX_QUALITY_LANE: main",
            ),
            (
                "if: needs.platform-impact.result == 'success'\n        continue-on-error: true",
                "if: always()\n        continue-on-error: true",
            ),
            (
                "name: ci-tested-impact-${{ github.run_attempt }}\n          path: target\n",
                "name: ci-tested-impact\n          path: target\n",
            ),
            (
                "name: ci-tested-impact-${{ github.run_attempt }}\n          path: target\n",
                "name: ci-tested-impact-${{ github.run_attempt }}\n          run-id: 12345\n          path: target\n",
            ),
            ("needs.linux-quality-workspace.result != 'success'", "false"),
        ] {
            assert!(
                validate_linux_quality_fanout(&replace(workflow, before, after)).is_err(),
                "{before}"
            );
        }
    }
}
