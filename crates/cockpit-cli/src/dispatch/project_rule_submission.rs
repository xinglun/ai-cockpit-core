use super::*;

pub(super) fn submit(
    repo: &std::path::Path,
    work_item: &str,
    runtime: &RuntimeContext,
    caller_supplied: bool,
) -> Result<()> {
    require_compatible(repo, runtime)?;
    let report = cockpit_repository::governance::rule_publication::qualified_local::submit_configured_ordinary_project_rule_report(
        repo, work_item, runtime, caller_supplied,
    );
    println!("{report}");
    if report["state"] != "published" {
        let reason = report["reason"]
            .as_str()
            .unwrap_or("submission_unavailable");
        anyhow::bail!("project rule submission stopped: {reason}");
    }
    Ok(())
}
