#[allow(dead_code)]
#[path = "../../cockpit-verification/src/bin/benchmark_io/mod.rs"]
mod benchmark_io;
#[path = "wi_performance/operations.rs"]
mod operations;
#[path = "wi_performance/probe.rs"]
mod probe;
#[path = "wi_performance/report.rs"]
mod report;

use operations::{Argument, Effect, OPERATIONS};
use probe::Sample;
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::Path, time::Duration};

const VERSION_SAMPLES: usize = 3;
const MAXIMUM_CHILDREN: usize = 12;
const CHILD_LIMIT: Duration = Duration::from_secs(10);

#[test]
fn smoke() {
    let binary = Path::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    let mut children = 0;
    let mut invoke = |arguments: &[String]| {
        children += 1;
        assert!(children <= MAXIMUM_CHILDREN, "child process budget");
        let sample = probe::run(binary, arguments, CHILD_LIMIT).expect("run the runtime binary");
        assert_eq!(
            sample.exit,
            Some(0),
            "{arguments:?}: {}",
            String::from_utf8_lossy(&sample.stderr)
        );
        sample
    };
    let versions: Vec<Sample> = (0..VERSION_SAMPLES)
        .map(|_| invoke(&["--version".to_owned()]))
        .collect();
    for operation in &OPERATIONS {
        let mut arguments: Vec<String> =
            operation.command.iter().map(ToString::to_string).collect();
        arguments.push("--help".into());
        let help = String::from_utf8(invoke(&arguments).stdout).expect("help text");
        for option in operation
            .invocation("repository", "item")
            .iter()
            .filter(|argument| argument.starts_with("--"))
        {
            assert!(
                help.contains(option.as_str()),
                "{}: {option}",
                operation.name
            );
        }
    }
    let digest = benchmark_io::file_digest(binary).expect("binary digest");
    let report = report::report("version", &versions, &digest, Value::Null).expect("report");
    assert_eq!(
        report["samples"].as_array().map(Vec::len),
        Some(VERSION_SAMPLES)
    );
    println!("{report}");
}

#[test]
fn report_keeps_every_raw_sample_and_marks_outliers() {
    let sample = |wall_ms: f64, exit: i32| Sample {
        exit: Some(exit),
        stdout: Vec::new(),
        stderr: Vec::new(),
        wall_ms,
        resources: json!({"available": false}),
    };
    let samples: Vec<Sample> = [
        (50.0, 0),
        (10.0, 0),
        (10.0, 0),
        (11.0, 0),
        (10.0, 0),
        (11.0, 0),
        (100.0, 0),
        (900_000.0, 1),
    ]
    .into_iter()
    .map(|(wall_ms, exit)| sample(wall_ms, exit))
    .collect();
    let report =
        report::report("synthetic", &samples, "digest", json!({"size": 0})).expect("report");
    let records = report["samples"].as_array().expect("records");
    assert_eq!(records.len(), samples.len());
    assert_eq!(records[0]["invocation"], "first");
    assert_eq!(records[6]["outlier"], true);
    assert_eq!(records[1]["outlier"], false);
    assert_eq!(records[7]["valid"], false);
    assert!(records[7]["outlier"].is_null());
    assert_eq!(report["statistics"]["validWarmSampleCount"], 6);
    assert_eq!(report["statistics"]["warm"]["p50Ms"], 10.0);
    assert!(report["statistics"]["warm"]["p95Ms"].is_null());
    assert_eq!(report["context"]["size"], 0);
    for metric in ["peakResidentMemory", "lockWait", "coldOperatingSystemCache"] {
        assert_eq!(report["unsupported"][metric]["available"], false);
    }
}

#[test]
fn operations_are_unique_and_declare_mutation() {
    let names: BTreeSet<_> = OPERATIONS.iter().map(|operation| operation.name).collect();
    assert_eq!(names.len(), OPERATIONS.len());
    assert!(OPERATIONS.len() + VERSION_SAMPLES <= MAXIMUM_CHILDREN);
    for operation in &OPERATIONS {
        assert!(operation.arguments.contains(&Argument::Repository));
        assert_eq!(
            operation.effect == Effect::ChangesState,
            operation.name == "archive"
        );
    }
    assert_eq!(
        OPERATIONS
            .iter()
            .filter(|operation| operation.effect == Effect::WritesDerivedData)
            .count(),
        1
    );
    let archived = OPERATIONS
        .iter()
        .find(|operation| operation.name == "archived_work_item_status")
        .expect("archived status");
    assert_eq!(
        archived.invocation("at", "one"),
        [
            "work-item",
            "status",
            "--repo",
            "at",
            "--id",
            "one",
            "--json"
        ]
    );
}
