use serde_json::Value;
#[cfg(unix)]
use serde_json::json;
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

fn probe(repo: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-coordination-cost"));
    command.current_dir(repo).env_remove("AI_COCKPIT_BIN");
    command
}

fn read(command: &mut Command) -> Value {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn unavailable_samples_preserve_the_raw_contract() {
    let temp = tempdir().unwrap();
    let dir = temp.path().join(".git/.ai-cockpit/coordination/nested");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("one"), "").unwrap();
    fs::write(dir.join("two"), "").unwrap();
    let report = read(&mut probe(temp.path()));
    assert_eq!(report["schemaVersion"], 1);
    assert_eq!(
        report["repository"],
        temp.path().canonicalize().unwrap().to_str().unwrap()
    );
    assert!(report["runtime"].is_null());
    assert_eq!(report["baselineComparison"]["state"], "unavailable");
    assert_eq!(report["benefitClaim"], "not_claimed");
    let samples = report["samples"].as_array().unwrap();
    assert_eq!(samples.len(), 3);
    for (sample, label) in samples.iter().zip(["cold", "first", "warm"]) {
        assert_eq!(sample["label"], label);
        assert_eq!(sample["state"], "unavailable");
        assert!(sample["elapsedMs"].as_f64().unwrap() >= 0.0);
        assert_eq!(sample["coordinationFileCount"], 2);
        assert_eq!(sample["processCount"], 0);
        assert_eq!(sample["temporaryDiskBytes"], 0);
        assert_eq!(
            sample["unavailableReason"],
            "candidate Runtime binary was not supplied"
        );
        assert!(sample["command"].is_null());
        assert!(sample["returnCode"].is_null());
    }
}

#[cfg(unix)]
#[test]
fn runtime_argument_overrides_environment_and_child_failure_is_reported() {
    let temp = tempdir().unwrap();
    let (success, failure) = if cfg!(target_os = "macos") {
        ("/usr/bin/true", "/usr/bin/false")
    } else {
        ("/bin/true", "/bin/false")
    };
    for (binary, override_arg, state, code, reason) in [
        (success, false, "observed", 0, Value::Null),
        (failure, true, "failed", 1, json!("inspect failed")),
    ] {
        let mut command = probe(temp.path());
        command.env("AI_COCKPIT_BIN", success).arg("--repo=.");
        if override_arg {
            command.args(["--binary", binary]);
        }
        let report = read(&mut command);
        assert_eq!(report["runtime"], binary);
        for sample in report["samples"].as_array().unwrap() {
            assert_eq!(sample["state"], state);
            assert_eq!(sample["returnCode"], code);
            assert_eq!(sample["processCount"], 1);
            assert_eq!(
                sample["command"],
                json!([
                    binary,
                    "work-item",
                    "coordination",
                    "inspect",
                    "--repo",
                    "."
                ])
            );
            assert_eq!(sample["unavailableReason"], reason);
        }
    }
}

#[test]
fn missing_option_value_prevents_a_report() {
    let temp = tempdir().unwrap();
    let output = probe(temp.path()).arg("--repo").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
}
