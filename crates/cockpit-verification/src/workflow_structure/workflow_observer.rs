use super::{Node, parse};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

fn get<'a, 'text>(
    map: &'a BTreeMap<Cow<'text, str>, Node<'text>>,
    key: &str,
) -> Result<&'a Node<'text>, String> {
    map.get(key)
        .ok_or_else(|| format!("workflow observer requires {key}"))
}

fn names<'a, 'text>(value: &'a Node<'text>) -> Result<BTreeSet<&'a str>, String> {
    value.seq()?.iter().map(Node::scalar).collect()
}

pub fn validate_workflow_observer(observer: &str, monitored: &[&str]) -> Result<(), String> {
    let monitored = monitored
        .iter()
        .map(|source| {
            let root = parse(source)?;
            Ok::<_, String>(get(root.map()?, "name")?.scalar()?.to_owned())
        })
        .collect::<Result<BTreeSet<_>, _>>()?;
    let parsed = parse(observer)?;
    let root = parsed.map()?;
    let events = get(root, "on")?.map()?;
    let completion = get(events, "workflow_run")?.map()?;
    if events.len() != 1
        || names(get(completion, "types")?)? != BTreeSet::from(["completed"])
        || names(get(completion, "workflows")?)?
            .iter()
            .copied()
            .ne(monitored.iter().map(String::as_str))
    {
        return Err("workflow observer must observe only the completed monitored workflows".into());
    }
    let permissions = get(root, "permissions")?.map()?;
    if permissions.len() != 2
        || ["actions", "contents"].iter().any(|scope| {
            permissions.get(*scope).and_then(|node| node.scalar().ok()) != Some("read")
        })
    {
        return Err("workflow observer must have actions: read and contents: read only".into());
    }
    let jobs = get(root, "jobs")?.map()?;
    if jobs.len() != 1 {
        return Err("workflow observer must only summarize the completed attempt".into());
    }
    let job = jobs
        .values()
        .next()
        .ok_or("workflow observer job missing")?
        .map()?;
    if job.contains_key("permissions") || job.contains_key("uses") {
        return Err(
            "workflow observer cannot grant extra permissions or call another workflow".into(),
        );
    }
    let steps = get(job, "steps")?.seq()?;
    let mut checkout = None;
    let mut read = None;
    let mut upload = None;
    for (index, item) in steps.iter().enumerate() {
        let step = item.map()?;
        if let Some(uses) = step.get("uses").map(Node::scalar).transpose()? {
            if uses.starts_with("actions/checkout@") && checkout.is_none() {
                let with = get(step, "with")?.map()?;
                if get(with, "ref")?.scalar()? != "${{ github.workflow_sha }}"
                    || get(with, "persist-credentials")?.scalar()? != "false"
                {
                    return Err(
                        "workflow observer must not execute candidate-controlled code".into(),
                    );
                }
                checkout = Some(index);
            } else if uses.starts_with("actions/upload-artifact@") && upload.is_none() {
                let with = get(step, "with")?.map()?;
                if get(with, "path")?.scalar()? != "target/workflow-observation/attempt.json"
                    || get(with, "if-no-files-found")?.scalar()? != "error"
                {
                    return Err(
                        "workflow observer must publish only its structured observation".into(),
                    );
                }
                upload = Some(index);
            } else if !uses.starts_with("dtolnay/rust-toolchain@") {
                return Err("unsupported action in read-only workflow observer".into());
            }
        } else if let Some(run) = step.get("run").map(Node::scalar).transpose()? {
            if read.is_some()
                || !run
                    .split_ascii_whitespace()
                    .any(|arg| arg == "cockpit-ci-workflow-observation")
            {
                return Err("workflow observer must run only its fixed observation program".into());
            }
            let env = get(step, "env")?.map()?;
            for (key, field) in [
                ("OBSERVED_WORKFLOW_RUN", "id"),
                ("OBSERVED_WORKFLOW_ATTEMPT", "run_attempt"),
                ("OBSERVED_WORKFLOW_HEAD", "head_sha"),
            ] {
                let expected = format!("{} github.event.workflow_run.{field} {}", "${{", "}}");
                if get(env, key)?.scalar()? != expected {
                    return Err(
                        "workflow observer must bind the exact delivered workflow attempt".into(),
                    );
                }
            }
            read = Some(index);
        }
    }
    if !matches!((checkout, read, upload), (Some(c), Some(r), Some(u)) if c < r && r < u) {
        return Err("workflow observer must check out trusted code, collect, then upload".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observer_refuses_write_permissions_wrong_attempt_and_candidate_checkout() {
        let observed = include_str!("../../../../.github/workflows/workflow-observation.yml");
        let ci = include_str!("../../../../.github/workflows/ci.yml");
        let release = include_str!("../../../../.github/workflows/release.yml");
        assert!(validate_workflow_observer(observed, &[ci, release]).is_ok());
        for (from, to) in [
            ("actions: read", "actions: write"),
            ("workflow_run.run_attempt", "workflow_run.id"),
            ("github.workflow_sha", "github.event.workflow_run.head_sha"),
            ("types: [completed]", "types: [requested]"),
        ] {
            assert!(
                validate_workflow_observer(&observed.replacen(from, to, 1), &[ci, release])
                    .is_err(),
                "{from}"
            );
        }
    }
}
