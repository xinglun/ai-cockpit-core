use cockpit_protocol::ReleasePlanEnvelope;
use cockpit_verification::gate_plan::GatePlan;
use serde_json::{Value, json};
use std::{fs::File, io::Read, path::Path};

pub(super) fn bind(path: &Path, route: &GatePlan) -> Option<Value> {
    use rustix::fs::{Mode, OFlags, open};
    let file = File::from(
        open(
            path,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK,
            Mode::empty(),
        )
        .ok()?,
    );
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    const LIMIT: u64 = 1024 * 1024;
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > LIMIT {
        return None;
    }
    let envelope: ReleasePlanEnvelope = serde_json::from_slice(&bytes).ok()?;
    envelope.verify().ok()?;
    let request = &envelope.plan.request;
    let run = std::env::var("GITHUB_RUN_ID").ok()?;
    let attempt = std::env::var("GITHUB_RUN_ATTEMPT").ok()?;
    (route.stage == "release"
        && std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
        && request.source_revision == route.head_revision
        && std::env::var("GITHUB_SHA").as_deref() == Ok(request.head_revision.as_str())
        && std::env::var("AI_COCKPIT_GOVERNANCE_RELEASE_PLAN_DIGEST").as_deref()
            == Ok(envelope.plan_digest.as_str())
        && run.parse::<std::num::NonZeroU64>().is_ok()
        && attempt.parse::<std::num::NonZeroU64>().is_ok())
    .then(|| {
        json!({
            "sourceRevision": route.head_revision,
            "planDigest": envelope.plan_digest,
            "runId": run,
            "runAttempt": attempt,
        })
    })
}
