use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    env, fs,
    io::Read,
    num::NonZeroU64,
    path::Path,
    process::{Command, Stdio},
};

const MAX_API_BYTES: u64 = 4 * 1024 * 1024;
const MAX_JOBS: usize = 256;
const MAX_STEPS_PER_JOB: usize = 256;

#[derive(Deserialize)]
struct Attempt {
    id: u64,
    run_attempt: u64,
    head_sha: String,
    status: String,
    conclusion: Option<String>,
    created_at: Option<String>,
    run_started_at: Option<String>,
}

#[derive(Deserialize)]
struct Page {
    jobs: Vec<Job>,
}

#[derive(Deserialize)]
struct Job {
    id: u64,
    run_id: u64,
    run_attempt: Option<u64>,
    #[serde(flatten)]
    observation: Observation,
    #[serde(default)]
    steps: Option<Vec<Observation>>,
}

#[derive(Deserialize)]
struct Observation {
    name: String,
    status: String,
    conclusion: Option<String>,
    started_at: Option<String>,
    completed_at: Option<String>,
    created_at: Option<String>,
    number: Option<u64>,
}

fn utc_seconds(raw: &str) -> Option<u64> {
    let bytes = raw.as_bytes();
    if bytes.len() != 20
        || [
            bytes[4], bytes[7], bytes[10], bytes[13], bytes[16], bytes[19],
        ] != *b"--T::Z"
    {
        return None;
    }
    let read = |start: usize, end: usize| {
        bytes[start..end].iter().try_fold(0_u64, |value, byte| {
            byte.is_ascii_digit()
                .then(|| value * 10 + u64::from(*byte - b'0'))
        })
    };
    let (year, month, day) = (read(0, 4)?, read(5, 7)?, read(8, 10)?);
    let (hour, minute, second) = (read(11, 13)?, read(14, 16)?, read(17, 19)?);
    let leap = |y: u64| y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    let months = [
        31,
        if leap(year) { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if year < 1970
        || !(1..=12).contains(&month)
        || !(1..=months[month as usize - 1]).contains(&day)
        || hour >= 24
        || minute >= 60
        || second >= 60
    {
        return None;
    }
    let leap_years = |y: u64| y / 4 - y / 100 + y / 400;
    let days = (year - 1970) * 365 + leap_years(year - 1) - leap_years(1969)
        + months[..month as usize - 1].iter().sum::<u64>()
        + day
        - 1;
    Some(days * 86400 + hour * 3600 + minute * 60 + second)
}

fn elapsed(start: Option<&str>, end: Option<&str>) -> Option<u64> {
    utc_seconds(end?)?
        .checked_sub(utc_seconds(start?)?)?
        .checked_mul(1000)
}

fn category(status: &str, conclusion: Option<&str>) -> &'static str {
    match (status, conclusion) {
        ("completed", Some("success")) => "passed",
        ("completed", Some("failure" | "timed_out" | "startup_failure" | "action_required")) => {
            "red"
        }
        ("completed", Some("cancelled")) => "cancelled",
        ("completed", Some("skipped")) => "not_run",
        ("completed", Some("neutral" | "stale")) => "inconclusive",
        ("queued" | "waiting" | "pending" | "requested" | "in_progress", _) => "nonterminal",
        _ => "evidence_unavailable",
    }
}

const STATES: [&str; 7] = [
    "passed",
    "red",
    "cancelled",
    "not_run",
    "inconclusive",
    "nonterminal",
    "evidence_unavailable",
];

fn tally<'a>(rows: impl Iterator<Item = &'a Value> + Clone) -> Value {
    let states: serde_json::Map<_, _> = STATES
        .into_iter()
        .map(|state| {
            let count = rows.clone().filter(|row| row["state"] == state).count();
            (state.to_owned(), count.into())
        })
        .collect();
    let red_timed_out = rows
        .clone()
        .filter(|row| row["state"] == "red" && row["providerConclusion"] == "timed_out")
        .count();
    json!({"total": rows.count(), "states": states, "redTimedOut": red_timed_out})
}

fn step_evidence(jobs: &[Value]) -> Value {
    let lists = jobs.iter().map(|job| job["steps"].as_array());
    json!({
        "unavailable": lists.clone().filter(Option::is_none).count(),
        "empty": lists.clone().flatten().filter(|steps| steps.is_empty()).count(),
        "listed": lists.flatten().filter(|steps| !steps.is_empty()).count(),
    })
}

fn safe_name(name: &str) -> Result<&str> {
    ensure!(
        !name.is_empty() && name.len() <= 256 && !name.chars().any(char::is_control),
        "provider observation has an invalid display name"
    );
    Ok(name)
}

fn row(value: &Observation) -> Result<Value> {
    let state = category(&value.status, value.conclusion.as_deref());
    let execution_observed = value.started_at.as_deref().and_then(utc_seconds).is_some()
        && state != "not_run"
        && !(state == "cancelled" && value.started_at == value.completed_at);
    let timing = execution_observed
        .then(|| elapsed(value.started_at.as_deref(), value.completed_at.as_deref()))
        .flatten();
    Ok(json!({
        "name": safe_name(&value.name)?, "number": value.number, "state": state,
        "providerConclusion": value.conclusion,
        "startedAt": value.started_at, "completedAt": value.completed_at,
        "elapsedMs": timing,
        "executionObserved": execution_observed,
        "queueMs": (state != "not_run").then(|| elapsed(value.created_at.as_deref(), value.started_at.as_deref())).flatten(),
    }))
}

fn report(attempt: &Attempt, pages: Vec<Page>) -> Result<Value> {
    ensure!(
        attempt.status == "completed",
        "workflow attempt is not terminal"
    );
    let mut seen = BTreeSet::new();
    let mut shadows = BTreeSet::new();
    let mut observations = Vec::new();
    let mut last_end = None;
    let mut red_jobs = 0;
    for job in pages.into_iter().flat_map(|page| page.jobs) {
        ensure!(
            job.run_id == attempt.id && job.id > 0 && seen.insert(job.id) && seen.len() <= MAX_JOBS,
            "workflow job evidence has a mismatched or duplicate identity"
        );
        if let Some(other) = job.run_attempt
            && other != attempt.run_attempt
        {
            shadows.insert(other);
            continue;
        }
        let mut job_row = row(&job.observation)?;
        let state = category(
            &job.observation.status,
            job.observation.conclusion.as_deref(),
        );
        if state == "red" {
            red_jobs += 1;
        }
        if state != "not_run"
            && let Some(end) = job
                .observation
                .completed_at
                .as_deref()
                .and_then(utc_seconds)
        {
            last_end = Some(last_end.map_or(end, |previous: u64| previous.max(end)));
        }
        job_row["jobId"] = job.id.into();
        if let Some(steps) = job.steps {
            ensure!(
                steps.len() <= MAX_STEPS_PER_JOB,
                "workflow step observation exceeds its bound"
            );
            let records = steps.iter().map(row).collect::<Result<Vec<_>>>()?;
            job_row["firstRedStep"] = records
                .iter()
                .find(|step| step["state"] == "red")
                .map_or(Value::Null, |step| step["name"].clone());
            job_row["steps"] = records.into();
        } else {
            job_row["steps"] = Value::Null;
        }
        observations.push(job_row);
    }
    ensure!(
        !observations.is_empty(),
        "no jobs in this workflow attempt were observed"
    );
    let wall = attempt
        .run_started_at
        .as_deref()
        .and_then(utc_seconds)
        .zip(last_end)
        .and_then(|(start, end)| end.checked_sub(start))
        .and_then(|seconds| seconds.checked_mul(1000));
    let job_tally = tally(observations.iter());
    let step_tally = tally(
        observations
            .iter()
            .filter_map(|job| job["steps"].as_array())
            .flatten(),
    );
    let step_evidence = step_evidence(&observations);
    Ok(json!({
        "schemaVersion": 1, "kind": "workflow_attempt_observation", "coverageClaimed": false,
        "runId": attempt.id, "attempt": attempt.run_attempt, "sourceHeadRevision": attempt.head_sha,
        "providerConclusion": attempt.conclusion, "observedWallMs": wall,
        "initialQueueMs": (attempt.run_attempt == 1).then(|| elapsed(attempt.created_at.as_deref(), attempt.run_started_at.as_deref())).flatten(),
        "redJobCount": red_jobs, "otherAttemptsExcluded": shadows,
        "jobTally": job_tally, "stepTally": step_tally, "stepEvidence": step_evidence,
        "jobs": observations
    }))
}

fn fetch(path: &str, paginate: bool) -> Result<Vec<u8>> {
    let mut command = Command::new("gh");
    command.arg("api");
    if paginate {
        command.args(["--paginate", "--slurp"]);
    }
    let mut child = command
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .context("provider output not piped")?
        .take(MAX_API_BYTES + 1)
        .read_to_end(&mut bytes);
    if read.is_err() || bytes.len() as u64 > MAX_API_BYTES {
        let _ = child.kill();
    }
    let status = child.wait()?;
    read?;
    ensure!(
        status.success() && bytes.len() as u64 <= MAX_API_BYTES,
        "bounded workflow attempt lookup failed"
    );
    Ok(bytes)
}

fn load() -> Result<Value> {
    let number = |key| -> Result<NonZeroU64> { Ok(env::var(key)?.parse()?) };
    let run = number("OBSERVED_WORKFLOW_RUN")?;
    let attempt = number("OBSERVED_WORKFLOW_ATTEMPT")?;
    let head = env::var("OBSERVED_WORKFLOW_HEAD")?;
    ensure!(
        head.len() == 40 && head.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "invalid head revision"
    );
    let repository = env::var("GITHUB_REPOSITORY")?;
    ensure!(
        repository.len() <= 160
            && repository.split('/').count() == 2
            && repository.split('/').all(|part| !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))),
        "invalid observed repository"
    );
    let endpoint = format!("repos/{repository}/actions/runs/{run}/attempts/{attempt}");
    let identity: Attempt = serde_json::from_slice(&fetch(&endpoint, false)?)?;
    ensure!(
        identity.id == run.get()
            && identity.run_attempt == attempt.get()
            && identity.head_sha == head,
        "provider returned a different workflow attempt"
    );
    report(
        &identity,
        serde_json::from_slice(&fetch(&format!("{endpoint}/jobs?per_page=100"), true)?)?,
    )
}

fn main() -> Result<()> {
    let data = load()?;
    let directory = Path::new("target/workflow-observation");
    fs::create_dir_all(directory)?;
    ensure!(
        fs::symlink_metadata(directory)?.is_dir(),
        "invalid observation directory"
    );
    serde_json::to_writer(fs::File::create_new(directory.join("attempt.json"))?, &data)?;
    println!(
        "Observed workflow attempt: {} red jobs; elapsed ms: {}.",
        data["redJobCount"], data["observedWallMs"]
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_parallel_elapsed_without_summing_and_distinguishes_skipped_and_red() {
        let identity = serde_json::from_value(json!({
            "id":42, "run_attempt":1, "head_sha":"a".repeat(40), "status":"completed", "conclusion":"failure",
            "created_at":"2026-12-14T08:00:00Z", "run_started_at":"2026-12-14T08:01:00Z"
        })).unwrap();
        let cases = vec![
            json!({"id":10,"run_id":42,"run_attempt":1,"name":"macOS", "status":"completed","conclusion":"success",
              "started_at":"2026-12-14T08:01:00Z","completed_at":"2026-12-14T08:06:00Z"}),
            json!({"id":11,"run_id":42,"run_attempt":1,"name":"Linux","status":"completed","conclusion":"failure",
            "started_at":"2026-12-14T08:02:00Z","completed_at":"2026-12-14T08:07:00Z","steps":[
              {"name":"workspace","status":"completed","conclusion":"timed_out","number":1},
              {"name":"not started","status":"completed","conclusion":"skipped","number":2}
            ]}),
            json!({"id":12,"run_id":42,"run_attempt":1,"name":"publish","status":"completed","conclusion":"skipped"}),
        ];
        let report = report(
            &identity,
            serde_json::from_value(json!([{"jobs":cases}])).unwrap(),
        )
        .unwrap();
        assert_eq!(report["observedWallMs"], 360_000);
        assert_eq!(report["initialQueueMs"], 60_000);
        assert_eq!(report["redJobCount"], 1);
        assert_eq!(report["jobs"][1]["firstRedStep"], "workspace");
        assert_eq!(report["jobs"][2]["state"], "not_run");
        assert!(report["jobs"][2]["elapsedMs"].is_null());
        assert_eq!(report["coverageClaimed"], false);
        let not_started = serde_json::from_value(json!({
            "name": "cancelled without a run", "status": "completed", "conclusion": "cancelled",
            "started_at": "2026-12-14T08:07:00Z", "completed_at": "2026-12-14T08:07:00Z"
        }))
        .unwrap();
        let not_started = row(&not_started).unwrap();
        assert_eq!(not_started["state"], "cancelled");
        assert_eq!(not_started["executionObserved"], false);
        assert!(not_started["elapsedMs"].is_null());
        assert_eq!(
            elapsed(Some("2028-02-29T23:59:59Z"), Some("2028-03-01T00:00:00Z")),
            Some(1000)
        );
        assert_eq!(utc_seconds("2026-02-29T00:00:00Z"), None);
    }

    #[test]
    fn counts_state_their_scope_and_keep_missing_step_evidence_apart_from_empty_lists() {
        let identity = serde_json::from_value(json!({
            "id":7, "run_attempt":2, "head_sha":"b".repeat(40), "status":"completed", "conclusion":"failure"
        }))
        .unwrap();
        let job = |id: u64, attempt: u64, status: &str, conclusion: &str| {
            json!({"id":id,"run_id":7,"run_attempt":attempt,"name":format!("job {id}"),
                "status":status,"conclusion":conclusion})
        };
        let mut timed_out = job(1, 2, "completed", "timed_out");
        timed_out["steps"] = json!([
            {"name":"limit","status":"completed","conclusion":"timed_out"},
            {"name":"open","status":"in_progress","conclusion":"timed_out"}
        ]);
        let mut empty = job(2, 2, "completed", "cancelled");
        empty["steps"] = json!([]);
        let mut null_list = job(3, 2, "completed", "failure");
        null_list["steps"] = Value::Null;
        let absent = job(4, 2, "queued", "timed_out");
        let mut earlier = job(5, 1, "completed", "timed_out");
        earlier["steps"] = json!([{"name":"old","status":"completed","conclusion":"timed_out"}]);
        let report = report(
            &identity,
            serde_json::from_value(
                json!([{"jobs":[timed_out, empty, null_list, absent, earlier]}]),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            report["jobTally"],
            json!({"total":4,"redTimedOut":1,"states":{"passed":0,"red":2,"cancelled":1,"not_run":0,
                "inconclusive":0,"nonterminal":1,"evidence_unavailable":0}})
        );
        assert_eq!(
            report["stepTally"],
            json!({"total":2,"redTimedOut":1,"states":{"passed":0,"red":1,"cancelled":0,"not_run":0,
                "inconclusive":0,"nonterminal":1,"evidence_unavailable":0}})
        );
        assert_eq!(
            report["stepEvidence"],
            json!({"unavailable":2,"empty":1,"listed":1})
        );
        assert_eq!(report["redJobCount"], 2);
        assert_eq!(report["schemaVersion"], 1);
        assert_eq!(report["coverageClaimed"], false);
        assert_eq!(report["jobs"][1]["steps"], json!([]));
        assert!(report["jobs"][2]["steps"].is_null());
        assert_eq!(report["otherAttemptsExcluded"], json!([1]));
    }

    #[test]
    fn a_job_without_a_run_attempt_counts_in_the_observed_attempt_and_old_fields_remain() {
        let identity = serde_json::from_value(json!({
            "id":9, "run_attempt":3, "head_sha":"c".repeat(40), "status":"completed", "conclusion":"failure"
        }))
        .unwrap();
        let step = json!([{"name":"step","status":"completed","conclusion":"success"}]);
        let absent = json!({"id":1,"run_id":9,"name":"absent","status":"completed","conclusion":"failure","steps":step});
        let mut unset = absent.clone();
        unset["id"] = 2.into();
        unset["name"] = "null".into();
        unset["run_attempt"] = Value::Null;
        let mut earlier = absent.clone();
        earlier["id"] = 3.into();
        earlier["run_attempt"] = 2.into();
        let report = report(
            &identity,
            serde_json::from_value(json!([{"jobs":[absent, unset, earlier]}])).unwrap(),
        )
        .unwrap();
        assert_eq!(report["jobTally"]["total"], 2);
        assert_eq!(report["stepTally"]["total"], 2);
        assert_eq!(report["stepEvidence"]["listed"], 2);
        assert_eq!(report["redJobCount"], 2);
        assert_eq!(report["otherAttemptsExcluded"], json!([2]));
        let fields: Vec<_> = report
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        let earlier_fields = [
            "attempt",
            "coverageClaimed",
            "initialQueueMs",
            "jobs",
            "kind",
            "observedWallMs",
            "otherAttemptsExcluded",
            "providerConclusion",
            "redJobCount",
            "runId",
            "schemaVersion",
            "sourceHeadRevision",
        ];
        let added = ["jobTally", "stepEvidence", "stepTally"];
        let expected: BTreeSet<_> = earlier_fields.into_iter().chain(added).collect();
        assert_eq!(fields.into_iter().collect::<BTreeSet<_>>(), expected);
    }
}
