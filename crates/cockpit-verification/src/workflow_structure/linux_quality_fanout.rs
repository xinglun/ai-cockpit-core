use super::{Node, parse};
use std::{borrow::Cow, collections::BTreeMap};

type Fields<'a> = BTreeMap<Cow<'a, str>, Node<'a>>;

const ENTRY: &str = "target/release/ai-cockpit __ci-quality-route run-hosted-gates";
const WORKSPACE: &str = "linux-quality-workspace";
const COMPLETION: &str = "linux-quality-complete";
const CONFIRM: &str = "Reject incomplete or inconsistent Linux quality lanes";

pub fn validate_linux_quality_fanout(workflow: &str) -> Result<(), String> {
    let root = parse(workflow)?;
    let jobs = field(root.map()?, "jobs")?.map()?;
    let main = field(jobs, "quality")?.map()?;
    let workspace = field(jobs, WORKSPACE)?.map()?;
    let completion = field(jobs, COMPLETION)?.map()?;
    for lane in [main, workspace] {
        require(
            text(lane, "runs-on")? == "ubuntu-24.04" && text(lane, "needs")? == "route",
            "Linux gate and workspace lanes must have separate native runners directly after route",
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
    let guard = named_step(completion, CONFIRM)?;
    require(
        [
            "needs.quality.result != 'success'",
            "needs.linux-quality-workspace.result != 'success'",
            "needs.quality.outputs.lane != needs.linux-quality-workspace.outputs.lane",
            "needs.quality.outputs.split != needs.linux-quality-workspace.outputs.split",
        ]
        .iter()
        .all(|clause| text(guard, "if").is_ok_and(|expression| expression.contains(clause)))
            && text(guard, "run")? == "exit 1",
        "Linux quality cannot treat missing or disagreeing lanes as success",
    )?;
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

    #[test]
    fn linux_quality_checks_live_graph_and_refuses_missing_or_same_role_lanes() {
        let workflow = include_str!("../../../../.github/workflows/ci.yml");
        validate_linux_quality_fanout(workflow).unwrap();
        for (before, after) in [
            (
                "needs: [route, quality, linux-quality-workspace]",
                "needs: [route, quality]",
            ),
            (
                "AI_COCKPIT_LINUX_QUALITY_LANE: workspace",
                "AI_COCKPIT_LINUX_QUALITY_LANE: main",
            ),
            ("needs.linux-quality-workspace.result != 'success'", "false"),
        ] {
            assert!(
                validate_linux_quality_fanout(&workflow.replace(before, after)).is_err(),
                "{before}"
            );
        }
    }
}
