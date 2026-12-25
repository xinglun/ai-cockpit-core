use super::{ROUTE, lower_hex};
use cap_fs_ext::DirExt;
use cap_std::fs::Dir;
use serde_json::{Value, json};
use std::{collections::BTreeSet, env, io::Read, num::NonZeroU64};

const ROUTE_BYTES: u64 = 1024 * 1024;
const REPORT_BYTES: u64 = 8 * 1024 * 1024;

struct Expected {
    source: String,
    plan: String,
    run: String,
    attempt: String,
}

impl Expected {
    fn read() -> Option<Self> {
        let value = Self {
            source: env::var("EXPECTED_RELEASE_SOURCE").ok()?,
            plan: env::var("EXPECTED_RELEASE_PLAN_DIGEST").ok()?,
            run: env::var("GITHUB_RUN_ID").ok()?,
            attempt: env::var("GITHUB_RUN_ATTEMPT").ok()?,
        };
        (lower_hex(&value.source, 40)
            && digest(&value.plan)
            && value.run.parse::<NonZeroU64>().is_ok()
            && value.attempt.parse::<NonZeroU64>().is_ok())
        .then_some(value)
    }
}

fn digest(value: &str) -> bool {
    value
        .strip_prefix("sha256:")
        .is_some_and(|hex| lower_hex(hex, 64))
}

pub(super) fn bounded(directory: &Dir, name: &str, limit: u64) -> Option<Vec<u8>> {
    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags, openat};
        std::fs::File::from(
            openat(
                directory,
                name,
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK,
                Mode::empty(),
            )
            .ok()?,
        )
    };
    #[cfg(not(unix))]
    let file = super::regular(directory, name).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

pub(super) fn observe(workspace: &Dir, source_output: &Dir) -> Value {
    let expected = Expected::read();
    let outcome = env::var("SOURCE_QUALITY_OUTCOME").ok();
    let evidence = expected.as_ref().and_then(|expected| {
        let download = workspace.open_dir_nofollow("target").ok()?;
        let route = bounded(&download, ROUTE, ROUTE_BYTES)?;
        if bounded(source_output, ROUTE, ROUTE_BYTES)? != route {
            return None;
        }
        observed(
            expected,
            &serde_json::from_slice(&route).ok()?,
            &serde_json::from_slice(&bounded(
                source_output,
                "repository-gates.json",
                REPORT_BYTES,
            )?)
            .ok()?,
        )
    });
    receipt(expected.as_ref(), outcome.as_deref(), evidence)
}

fn ids(value: &Value) -> Option<Vec<&str>> {
    let mut seen = BTreeSet::new();
    value
        .as_array()?
        .iter()
        .map(|item| {
            let id = item.as_str()?;
            (!id.is_empty()
                && id.len() <= 128
                && id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                && seen.insert(id))
            .then_some(id)
        })
        .collect()
}

fn observed(expected: &Expected, route: &Value, report: &Value) -> Option<Value> {
    let binding = &report["route"];
    if route["kind"] != "repository_quality_route"
        || route["stage"] != "release"
        || route["headRevision"] != expected.source
        || report["schemaVersion"] != 2
        || binding["releaseDiagnosticBinding"]
            != json!({
                "sourceRevision": expected.source, "planDigest": expected.plan,
                "runId": expected.run, "runAttempt": expected.attempt,
            })
        || !["manifestDigest", "receiptDigest"]
            .iter()
            .all(|key| route[*key].as_str().is_some_and(digest) && route[*key] == binding[*key])
        || !["requiredGateIds", "executionOrder"]
            .iter()
            .all(|key| route[*key] == binding[*key])
        || route["executionOrder"] != report["executionOrder"]
        || !report["reusedGateIds"]
            .as_array()
            .is_some_and(Vec::is_empty)
        || !matches!(
            report["state"].as_str(),
            Some("failed" | "running" | "interrupted" | "passed" | "partial")
        )
    {
        return None;
    }

    let order = ids(&route["executionOrder"])?;
    let required = ids(&route["requiredGateIds"])?;
    let all: BTreeSet<_> = order.iter().copied().collect();
    if all.is_empty() || all != required.into_iter().collect() {
        return None;
    }
    let launched: BTreeSet<_> = ids(&report["launchedGateIds"])?.into_iter().collect();
    let rows = report["gates"].as_array()?;
    if !launched.is_subset(&all)
        || rows.len() > order.len()
        || rows.iter().zip(&order).any(|(row, id)| row["id"] != *id)
    {
        return None;
    }

    let first = rows.iter().find(|row| row["state"] == "failed").map(|row| {
        let gate = row["id"].as_str().expect("matched the typed gate order");
        let code = row["failureCode"].as_str();
        let cause = match code {
            Some("gate_timeout") if launched.contains(gate) && row["timedOut"] == true => {
                "gate_timed_out"
            }
            Some(code)
                if launched.contains(gate)
                    && code.strip_prefix("quality_gate_failed:") == Some(gate) =>
            {
                "gate_failed"
            }
            Some(code)
                if launched.contains(gate)
                    && code.strip_prefix("gate_launch_failed:") == Some(gate) =>
            {
                "launch_failed"
            }
            Some("gate_test_execution_unconfirmed") if launched.contains(gate) => {
                "gate_execution_unconfirmed"
            }
            _ => "gate_cause_unconfirmed",
        };
        json!({"gateId":gate,"cause":cause,"elapsedMs":null})
    });
    let explicitly_not_started = rows
        .iter()
        .filter(|row| row["state"] == "blocked")
        .filter_map(|row| row["id"].as_str())
        .filter(|id| !launched.contains(id))
        .collect::<Vec<_>>();
    Some(json!({
        "firstObservedFailure": first,
        "notStartedObservedGateIds": explicitly_not_started,
        "notStartedCoverage": "observed_blocked_only",
    }))
}

fn receipt(expected: Option<&Expected>, outcome: Option<&str>, progress: Option<Value>) -> Value {
    let dispatch = match outcome {
        Some("cancelled") => "cancelled",
        Some("skipped") => "not_started",
        Some("failure") => "failed",
        Some("success") => "completed",
        _ => "unconfirmed",
    };
    json!({
        "schemaVersion":2,
        "kind":"release_source_quality_failure",
        "state":"failed",
        "failureCode":"source_quality_failed",
        "dispatchOutcome":dispatch,
        "terminationReason":"unconfirmed",
        "sourceRevision":expected.map(|value| &value.source),
        "planDigest":expected.map(|value| &value.plan),
        "evidenceState":if progress.is_some() {"bound_observation"} else {"unconfirmed"},
        "progress":progress,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cap_std::ambient_authority;

    fn fixture() -> (Expected, Value, Value) {
        let expected = Expected {
            source: "a".repeat(40),
            plan: format!("sha256:{}", "b".repeat(64)),
            run: "12".into(),
            attempt: "3".into(),
        };
        let route = json!({
            "kind":"repository_quality_route","stage":"release","headRevision":expected.source,
            "manifestDigest":format!("sha256:{}", "c".repeat(64)),
            "receiptDigest":format!("sha256:{}", "d".repeat(64)),
            "requiredGateIds":["lint","build","acceptance"],"executionOrder":["lint","build","acceptance"],
        });
        let report = json!({
            "schemaVersion":2,"state":"running","executionOrder":route["executionOrder"],
            "route":{
                "manifestDigest":route["manifestDigest"],"receiptDigest":route["receiptDigest"],
                "requiredGateIds":route["requiredGateIds"],"executionOrder":route["executionOrder"],
                "releaseDiagnosticBinding":{
                    "sourceRevision":expected.source,"planDigest":expected.plan,
                    "runId":expected.run,"runAttempt":expected.attempt,
                },
            },
            "launchedGateIds":["lint"],"reusedGateIds":[],"gates":[{"id":"lint","state":"passed"}],
        });
        (expected, route, report)
    }

    #[test]
    fn no_evidence_and_different_candidate_or_attempt_do_not_confirm_progress() {
        let (expected, mut route, mut report) = fixture();
        let missing = receipt(Some(&expected), Some("failure"), None);
        assert_eq!(missing["evidenceState"], "unconfirmed");
        assert!(missing["progress"].is_null());
        assert_eq!(
            receipt(Some(&expected), Some("skipped"), None)["dispatchOutcome"],
            "not_started"
        );
        for (field, forged) in [
            ("sourceRevision", "different source"),
            ("planDigest", "different plan"),
            ("runId", "11"),
            ("runAttempt", "2"),
        ] {
            let mut changed = report.clone();
            changed["route"]["releaseDiagnosticBinding"][field] = json!(forged);
            assert!(observed(&expected, &route, &changed).is_none(), "{field}");
        }
        report["launchedGateIds"] = json!(["lint", "lint"]);
        assert!(observed(&expected, &route, &report).is_none());
        route["headRevision"] = json!("e".repeat(40));
        assert!(observed(&expected, &route, &fixture().2).is_none());
    }

    #[test]
    fn cancellation_with_a_prior_checkpoint_does_not_mean_an_unobserved_gate_never_started() {
        let (expected, route, report) = fixture();
        let observed = observed(&expected, &route, &report).unwrap();
        let result = receipt(Some(&expected), Some("cancelled"), Some(observed));
        assert_eq!(result["dispatchOutcome"], "cancelled");
        assert_eq!(result["terminationReason"], "unconfirmed");
        assert!(result["progress"]["firstObservedFailure"].is_null());
        assert_eq!(result["progress"]["notStartedObservedGateIds"], json!([]));
        assert_eq!(
            result["progress"]["notStartedCoverage"],
            "observed_blocked_only"
        );
    }

    #[test]
    fn terminal_failure_and_backed_gate_timeout_are_distinct_without_echoing_logs() {
        let (expected, route, mut report) = fixture();
        report["state"] = json!("failed");
        report["launchedGateIds"] = json!(["lint", "build"]);
        report["gates"] = json!([
            {"id":"lint","state":"failed","failureCode":"quality_gate_failed:lint","detail":"private output"},
            {"id":"build","state":"failed","failureCode":"gate_timeout","timedOut":true},
            {"id":"acceptance","state":"blocked"}
        ]);
        let value = observed(&expected, &route, &report).unwrap();
        assert_eq!(
            value["firstObservedFailure"],
            json!({"gateId":"lint","cause":"gate_failed","elapsedMs":null})
        );
        assert_eq!(value["notStartedObservedGateIds"], json!(["acceptance"]));
        assert!(!value.to_string().contains("private output"));
        report["gates"][0]["state"] = json!("passed");
        let value = observed(&expected, &route, &report).unwrap();
        assert_eq!(
            value["firstObservedFailure"],
            json!({"gateId":"build","cause":"gate_timed_out","elapsedMs":null})
        );
        report["gates"][1]["timedOut"] = json!(false);
        assert_eq!(
            observed(&expected, &route, &report).unwrap()["firstObservedFailure"]["cause"],
            "gate_cause_unconfirmed"
        );
    }

    #[test]
    fn failure_receipt_is_idempotent_and_never_replaces_prior_evidence() {
        let root = tempfile::tempdir().unwrap();
        let directory = Dir::open_ambient_dir(root.path(), ambient_authority()).unwrap();
        let initial = b"original synthetic diagnostic";
        super::super::store_failure_receipt(&directory, initial).unwrap();
        super::super::store_failure_receipt(&directory, initial).unwrap();
        assert!(
            super::super::store_failure_receipt(&directory, b"conflicting diagnostic").is_err()
        );
        assert_eq!(
            directory.read(super::super::FAILURE_RECEIPT).unwrap(),
            initial
        );
        assert_eq!(directory.entries().unwrap().count(), 1);
    }

    #[test]
    fn accepts_only_bounded_regular_evidence_without_following_links() {
        let root = tempfile::tempdir().unwrap();
        let directory = Dir::open_ambient_dir(root.path(), ambient_authority()).unwrap();
        assert!(bounded(&directory, "missing", 4).is_none());
        directory.write("file", b"{}").unwrap();
        assert_eq!(bounded(&directory, "file", 2).unwrap(), b"{}");
        assert!(bounded(&directory, "file", 1).is_none());
        assert!(bounded(&directory, ".", 4).is_none());
        #[cfg(unix)]
        {
            directory.symlink("file", "link").unwrap();
            assert!(bounded(&directory, "link", 4).is_none());
        }
    }
}
