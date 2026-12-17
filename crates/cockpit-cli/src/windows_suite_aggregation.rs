use crate::zip_directory::verify_directory_count;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use zip::read::ZipArchive;

#[path = "windows_suite_receipt_rule.rs"]
mod windows_suite_receipt_rule;

use windows_suite_receipt_rule::may_record_windows_suite;

const SUITES: [&str; 3] = [
    "boundaries",
    "repository-library-lifecycle",
    "repository-library-remaining",
];
const MEMBERS: [&str; 2] = ["ci-revision-binding.json", "windows-suite-result.json"];
const MEMBER_LIMIT: u64 = 16_384;
const SUCCESS: &str =
    "all selected Windows suites passed for this exact run, source and tested revision";

#[derive(Debug)]
pub(super) struct AggregationFailure(String);

impl std::fmt::Display for AggregationFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

fn required_environment(name: &str) -> Result<String, AggregationFailure> {
    env::var(name).map_err(|_| AggregationFailure(format!("missing environment variable {name}")))
}

fn is_full_revision(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn require(condition: bool, message: &str) -> Result<(), AggregationFailure> {
    if condition {
        Ok(())
    } else {
        Err(AggregationFailure(message.to_owned()))
    }
}

fn json_member<T: Read + std::io::Seek>(
    archive: &mut ZipArchive<T>,
    index: usize,
) -> Result<(String, Value), AggregationFailure> {
    let mut member = archive
        .by_index(index)
        .map_err(|_| AggregationFailure("Windows suite archive checksum failed".to_owned()))?;
    let name = member
        .name()
        .map_err(|_| AggregationFailure("unsafe Windows suite archive".to_owned()))?
        .into_owned();
    require(!member.is_dir(), "unsafe Windows suite archive")?;
    require(
        !member
            .unix_mode()
            .is_some_and(|mode| mode & 0o170000 == 0o120000),
        "unsafe Windows suite archive",
    )?;
    require(
        member.size() <= MEMBER_LIMIT,
        "unsafe Windows suite archive",
    )?;
    let expected_size = member.size();
    let mut bytes = Vec::new();
    let mut bounded = (&mut member).take(MEMBER_LIMIT + 1);
    bounded
        .read_to_end(&mut bytes)
        .map_err(|_| AggregationFailure("Windows suite archive checksum failed".to_owned()))?;
    require(
        bytes.len() as u64 <= MEMBER_LIMIT && bytes.len() as u64 == expected_size,
        "unsafe Windows suite archive",
    )?;
    let json_bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    let value = serde_json::from_slice(json_bytes)
        .map_err(|_| AggregationFailure("invalid Windows suite records".to_owned()))?;
    Ok((name, value))
}

fn archive_records(path: &Path) -> Result<(Value, Value), AggregationFailure> {
    let file = File::open(path)
        .map_err(|_| AggregationFailure("invalid Windows suite archive".to_owned()))?;
    let mut file = file;
    let mut archive = ZipArchive::new(&mut file)
        .map_err(|_| AggregationFailure("invalid Windows suite archive".to_owned()))?;
    let count = archive.len();
    let central_start = archive.central_directory_start();
    require(
        count == MEMBERS.len(),
        "Windows suite archive identities differ",
    )?;
    let mut records = BTreeMap::new();
    for index in 0..count {
        let (name, value) = json_member(&mut archive, index)?;
        records.insert(name, value);
    }
    require(
        records.len() == MEMBERS.len() && MEMBERS.iter().all(|name| records.contains_key(*name)),
        "Windows suite archive identities differ",
    )?;
    verify_directory_count(archive.into_inner(), central_start, count)
        .map_err(|_| AggregationFailure("Windows suite archive identities differ".to_owned()))?;
    let binding = records
        .remove("ci-revision-binding.json")
        .ok_or_else(|| AggregationFailure("invalid Windows suite records".to_owned()))?;
    let result = records
        .remove("windows-suite-result.json")
        .ok_or_else(|| AggregationFailure("invalid Windows suite records".to_owned()))?;
    Ok((binding, result))
}

fn only_archive(directory: &Path) -> Result<PathBuf, AggregationFailure> {
    let metadata = fs::symlink_metadata(directory)
        .map_err(|_| AggregationFailure("missing Windows suite artifacts".to_owned()))?;
    require(
        metadata.is_dir() && !metadata.file_type().is_symlink(),
        "missing Windows suite artifacts",
    )?;
    let mut entries = fs::read_dir(directory)
        .map_err(|_| AggregationFailure("missing Windows suite artifacts".to_owned()))?;
    let first = entries.next().transpose().map_err(|_| {
        AggregationFailure("one regular Windows suite archive is required".to_owned())
    })?;
    let Some(first) = first else {
        return Err(AggregationFailure(
            "one regular Windows suite archive is required".to_owned(),
        ));
    };
    let extra = entries.next().transpose().map_err(|_| {
        AggregationFailure("one regular Windows suite archive is required".to_owned())
    })?;
    let file_type = first.file_type().map_err(|_| {
        AggregationFailure("one regular Windows suite archive is required".to_owned())
    })?;
    require(
        extra.is_none() && file_type.is_file() && !file_type.is_symlink(),
        "one regular Windows suite archive is required",
    )?;
    Ok(first.path())
}

fn record_field<'a>(record: &'a Value, field: &str) -> Option<&'a Value> {
    record.as_object()?.get(field)
}

fn text_field<'a>(record: &'a Value, field: &str) -> Option<&'a str> {
    record_field(record, field)?.as_str()
}

fn validate_binding(
    binding: &Value,
    event: &str,
    tested: &str,
    source: &str,
    event_base: &str,
) -> Result<(), AggregationFailure> {
    require(
        record_field(binding, "schemaVersion") == Some(&Value::from(1))
            && text_field(binding, "kind") == Some("ci_revision_binding")
            && text_field(binding, "eventName") == Some(event)
            && text_field(binding, "testedRevision") == Some(tested)
            && text_field(binding, "sourceHeadRevision") == Some(source)
            && text_field(binding, "routeHeadRevision") == Some(source)
            && text_field(binding, "eventBaseRevision") == Some(event_base),
        "Windows source/tested/event binding differs",
    )?;
    let parents = record_field(binding, "testedParents")
        .and_then(Value::as_array)
        .ok_or_else(|| AggregationFailure("invalid Windows parent lineage".to_owned()))?;
    require(
        parents
            .iter()
            .all(|parent| parent.as_str().is_some_and(is_full_revision)),
        "invalid Windows parent lineage",
    )?;
    let expected_base = parents.first().and_then(Value::as_str).unwrap_or("");
    require(
        text_field(binding, "testedBaseRevision") == Some(expected_base),
        "Windows tested base does not match its parent",
    )?;
    if event == "pull_request" {
        require(
            parents.len() == 2 && parents.get(1).and_then(Value::as_str) == Some(source),
            "Windows PR merge lineage differs",
        )?;
    }
    Ok(())
}

struct RevisionContext {
    event: String,
    tested: String,
    source: String,
    event_base: String,
}

impl RevisionContext {
    fn read() -> Result<Self, AggregationFailure> {
        let tested = required_environment("GITHUB_SHA")?;
        let event = required_environment("EVENT_NAME")?;
        require(
            event == "push" || event == "pull_request",
            "unsupported Windows event",
        )?;
        let (source, event_base) = if event == "pull_request" {
            (
                required_environment("PR_HEAD_SHA")?,
                required_environment("PR_BASE_SHA")?,
            )
        } else {
            (tested.clone(), String::new())
        };
        require(
            is_full_revision(&tested) && is_full_revision(&source),
            "invalid trusted Windows revision context",
        )?;
        if event == "pull_request" {
            require(is_full_revision(&event_base), "invalid trusted PR base")?;
        }
        Ok(Self {
            event,
            tested,
            source,
            event_base,
        })
    }

    fn validate(&self, binding: &Value) -> Result<(), AggregationFailure> {
        validate_binding(
            binding,
            &self.event,
            &self.tested,
            &self.source,
            &self.event_base,
        )
    }
}

pub(super) fn all_suites() -> impl Iterator<Item = &'static str> {
    SUITES.into_iter()
}

pub(super) fn selected_suites() -> Result<Vec<String>, AggregationFailure> {
    let Some(raw) = env::var_os("WINDOWS_SELECTED_SUITES") else {
        return Ok(all_suites().map(str::to_owned).collect());
    };
    let raw = raw
        .to_str()
        .ok_or_else(|| AggregationFailure("invalid selected Windows suites".into()))?;
    let suites: Vec<String> = serde_json::from_str(raw)
        .map_err(|_| AggregationFailure("invalid selected Windows suites".into()))?;
    let ordered = SUITES
        .into_iter()
        .filter(|suite| suites.iter().any(|entry| entry.as_str() == *suite));
    require(
        ordered.eq(suites.iter().map(String::as_str)),
        "invalid selected Windows suites",
    )?;
    require(
        suites.iter().any(|suite| suite == SUITES[1])
            == suites.iter().any(|suite| suite == SUITES[2]),
        "Windows repository-library selection must include both native shards",
    )?;
    Ok(suites)
}

fn aggregate() -> Result<usize, AggregationFailure> {
    let selected = selected_suites()?;
    let expected = if selected.is_empty() {
        "skipped"
    } else {
        "success"
    };
    require(
        required_environment("SUITES_RESULT")? == expected,
        "Windows matrix did not complete successfully",
    )?;
    let revision = RevisionContext::read()?;
    let repository = required_environment("GITHUB_REPOSITORY")?;
    let run_id = required_environment("GITHUB_RUN_ID")?;
    let run_attempt = required_environment("GITHUB_RUN_ATTEMPT")?;
    let root = env::current_dir()
        .map_err(|_| AggregationFailure("cannot inspect Windows suite artifacts".to_owned()))?;
    let mut previous_binding: Option<Value> = None;
    let mut observed = [false; SUITES.len()];
    for (index, suite) in SUITES.into_iter().enumerate() {
        let directory = root.join("target/windows-results").join(suite);
        if !selected.iter().any(|selected| selected == suite) {
            require(
                matches!(fs::symlink_metadata(&directory), Err(error) if error.kind() == std::io::ErrorKind::NotFound),
                "unexpected receipt for an unselected Windows suite",
            )?;
            continue;
        }
        let path = only_archive(&directory)?;
        let (binding, result) = archive_records(&path)?;
        require(
            result.is_object() && binding.is_object(),
            "invalid Windows suite records",
        )?;
        require(
            record_field(&result, "schemaVersion") == Some(&Value::from(1))
                && text_field(&result, "state") == Some("passed")
                && text_field(&result, "suite") == Some(suite)
                && record_field(&result, "binding") == Some(&binding),
            "Windows suite completion or binding differs",
        )?;
        require(
            text_field(&result, "repository") == Some(&repository)
                && text_field(&result, "runId") == Some(&run_id)
                && text_field(&result, "runAttempt") == Some(&run_attempt),
            "Windows suite is from another repository, run or attempt",
        )?;
        revision.validate(&binding)?;
        require(
            previous_binding
                .as_ref()
                .is_none_or(|previous| previous == &binding),
            "Windows suites tested different revisions",
        )?;
        previous_binding = Some(binding);
        observed[index] = true;
    }
    require(
        may_record_windows_suite!(
            selected.len() == observed.iter().filter(|&&seen| seen).count(),
            selected.iter().any(|suite| suite == SUITES[1]),
            observed[1],
            observed[2]
        ),
        "Windows repository-library shards did not both complete successfully",
    )?;
    Ok(selected.len())
}

pub(super) fn current_local_binding(target: &Path) -> Result<Value, AggregationFailure> {
    let fail = |error: &dyn std::fmt::Display| AggregationFailure(error.to_string());
    let input = target.join(MEMBERS[0]);
    require(
        fs::symlink_metadata(target).is_ok_and(|metadata| metadata.is_dir())
            && fs::symlink_metadata(&input).is_ok_and(|metadata| metadata.is_file()),
        "regular Windows suite revision binding is required",
    )?;
    let mut bytes = Vec::new();
    File::open(input)
        .map_err(|error| fail(&error))?
        .take(MEMBER_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| fail(&error))?;
    require(
        bytes.len() as u64 <= MEMBER_LIMIT,
        "Windows suite revision binding exceeds its size limit",
    )?;
    let binding = serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
        .map_err(|error| fail(&error))?;
    RevisionContext::read()?.validate(&binding)?;
    Ok(binding)
}

fn record_success() -> Result<(), AggregationFailure> {
    let suite = required_environment("SUITE")?;
    require(SUITES.contains(&suite.as_str()), "unknown Windows suite")?;
    let target = Path::new("target");
    let binding = current_local_binding(target)?;
    let first = env::var("WINDOWS_REPOSITORY_LIBRARY_FIRST");
    let second = env::var("WINDOWS_REPOSITORY_LIBRARY_SECOND");
    let outcomes = (first.as_deref(), second.as_deref());
    require(
        match suite.as_str() {
            "boundaries" => matches!(outcomes, (Ok("skipped"), Ok("skipped"))),
            "repository-library-lifecycle" => matches!(outcomes, (Ok("success"), Ok("skipped"))),
            "repository-library-remaining" => matches!(outcomes, (Ok("skipped"), Ok("success"))),
            _ => false,
        },
        "Windows suite did not execute exactly its assigned native repository-library shard",
    )?;
    let receipt = bound_suite_receipt(&suite, &binding)?;
    let fail = |error: &dyn std::fmt::Display| AggregationFailure(error.to_string());
    let mut output = File::create_new(target.join(MEMBERS[1])).map_err(|error| fail(&error))?;
    serde_json::to_writer_pretty(&mut output, &receipt).map_err(|error| fail(&error))?;
    writeln!(output).map_err(|error| fail(&error))?;
    Ok(())
}

pub(super) fn bound_suite_receipt(
    suite: &str,
    binding: &Value,
) -> Result<Value, AggregationFailure> {
    let receipt = json!({
        "schemaVersion": 1,
        "state": "passed",
        "suite": suite,
        "repository": required_environment("GITHUB_REPOSITORY")?,
        "runId": required_environment("GITHUB_RUN_ID")?,
        "runAttempt": required_environment("GITHUB_RUN_ATTEMPT")?,
        "binding": binding,
    });
    Ok(receipt)
}

pub fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    let arguments = arguments.collect::<Vec<_>>();
    let result = match arguments.as_slice() {
        [] => aggregate().map(|count| Some(match count {
            0 => "Windows suites not applicable: none selected by the same-run platform decision",
            1 => "the selected Windows suite passed for this exact run, source and tested revision",
            _ => SUCCESS,
        })),
        [argument] if argument == "--record-success" => record_success().map(|()| None),
        _ => {
            eprintln!("Windows suite aggregation accepts only --record-success or no arguments");
            return 2;
        }
    };
    match result {
        Ok(success) => {
            if let Some(success) = success {
                println!("{success}");
            }
            0
        }
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}
