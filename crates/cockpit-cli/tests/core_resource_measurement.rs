use std::{fs, process::Command, time::Instant};

fn initialize_fixture(directory: &std::path::Path) {
    let git = Command::new("git")
        .args(["init", "-q"])
        .current_dir(directory)
        .status()
        .expect("git init");
    assert!(git.success());
    fs::write(directory.join("Cargo.toml"), "[workspace]\nmembers=[]\n").expect("cargo");
}

#[test]
fn core_read_commands_capture_live_resource_evidence() {
    use cockpit_verification::serial_child_resource_usage::measure_serial_child_resources;

    let fixture_owner = tempfile::TempDir::new().expect("fixture owner");
    let owned_repo = fixture_owner.path();
    initialize_fixture(owned_repo);
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let attach = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(owned_repo)
        .output()
        .expect("attach");
    assert!(attach.status.success());

    let mut evidence = Vec::new();
    for operation in ["inspect", "status", "doctor", "observe", "diagnose"] {
        let (output, counters) = measure_serial_child_resources(|| {
            let started = Instant::now();
            let output = Command::new(binary)
                .args([operation, "--repo"])
                .arg(owned_repo)
                .output()
                .expect("Core read command");
            (output, started.elapsed())
        });
        let (output, elapsed) = output;
        assert!(output.status.success(), "{operation}");
        let _: serde_json::Value =
            serde_json::from_slice(&output.stdout).expect("command outcome JSON");
        let measured = cfg!(any(target_os = "linux", target_os = "macos"));
        assert_eq!(
            counters["available"].as_bool(),
            Some(measured),
            "{operation}"
        );
        if measured {
            assert_eq!(counters["scope"], "serial_reaped_children", "{operation}");
            for key in [
                "cpuUserMicros",
                "cpuSystemMicros",
                "inputBlockOperations",
                "outputBlockOperations",
            ] {
                assert!(counters[key].is_u64(), "{operation}: {key}");
            }
        }
        evidence.push(serde_json::json!({
            "operation": operation,
            "elapsedMicros": elapsed.as_micros(),
            "childResourceUsage": counters
        }));
    }
    eprintln!(
        "{}",
        serde_json::json!({
            "kind": "core_live_read_resource_evidence",
            "performanceDecision": "needs_comparable_baseline_and_approved_budget",
            "measurements": evidence
        })
    );
}
