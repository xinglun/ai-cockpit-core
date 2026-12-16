use super::{Node, parse};

pub fn validate_release_action_references(source: &str) -> Result<(), String> {
    let root = parse(source)?;
    let jobs = root
        .map()?
        .get("jobs")
        .ok_or("release workflow needs jobs")?;
    for (job_id, job) in jobs.map()? {
        let job = job.map()?;
        if let Some(reference) = job.get("uses") {
            check_reference(reference, &format!("release job {job_id}"))?;
        }
        if let Some(steps) = job.get("steps") {
            for (index, step) in steps.seq()?.iter().enumerate() {
                if let Some(reference) = step.map()?.get("uses") {
                    check_reference(
                        reference,
                        &format!("release job {job_id} step {}", index + 1),
                    )?;
                }
            }
        }
    }
    Ok(())
}

fn check_reference(reference: &Node<'_>, location: &str) -> Result<(), String> {
    let value = reference
        .scalar()
        .map_err(|_| format!("{location}: action reference must be a YAML scalar"))?;
    if let Some(path) = value.strip_prefix("./")
        && normalized_path(path)
    {
        return Ok(());
    }
    if let Some((path, digest)) = value.split_once('@')
        && path.split('/').count() >= 2
        && normalized_path(path)
        && digest.len() == 40
        && digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Ok(());
    }
    Err(format!(
        "{location}: pin the external action or reusable workflow to a full lowercase commit SHA, or use a normalized local ./ reference"
    ))
}

fn normalized_path(path: &str) -> bool {
    !path.bytes().any(|byte| {
        byte.is_ascii_whitespace()
            || byte.is_ascii_control()
            || matches!(byte, b'@' | b'#' | b'\\' | b':' | b'{' | b'}' | b'$')
    }) && path
        .split('/')
        .all(|part| !part.is_empty() && !matches!(part, "." | ".."))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIN: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn release_workflow_action_pinning_accepts_current_yaml_pinned_and_local_routes() {
        let current = include_str!("../../../../.github/workflows/release.yml");
        assert!(validate_release_action_references(current).is_ok());
        let input = format!(
            "jobs:\n  caller:\n    uses: owner/project/.github/workflows/check.yml@{PIN}\n  steps:\n    steps:\n      - name: checked\n        uses: 'owner/action@{PIN}'\n      - uses: ./.github/actions/local\n      - run: |\n          uses: not-an-action\n"
        );
        assert!(validate_release_action_references(&input).is_ok());
    }

    #[test]
    fn release_workflow_action_pinning_rejects_unpinned_steps_and_jobs_without_execution() {
        for body in [
            "    steps:\n      - uses: owner/action@version-alias\n",
            "    steps:\n      - name: mutable\n        uses: 'owner/action@v12'\n",
            "    steps: [{uses: 'owner/action@develop'}]\n",
            "    uses: owner/project/.github/workflows/check.yml@release-channel\n",
            "    steps:\n      - uses: owner/action\n",
            "    steps:\n      - uses: ./../foreign\n",
        ] {
            let workflow = format!("jobs:\n  example:\n{body}");
            let failure = validate_release_action_references(&workflow).unwrap_err();
            assert!(failure.contains("release job example"), "{failure}");
            assert!(failure.contains("full lowercase commit SHA"), "{failure}");
        }
    }
}
