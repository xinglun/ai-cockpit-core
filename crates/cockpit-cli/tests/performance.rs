use std::{
    fs,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

static NEXT_REPOSITORY_ID: AtomicU64 = AtomicU64::new(0);

fn fixture() -> std::path::PathBuf {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "cockpit-performance-{}-{suffix}-{sequence}",
        std::process::id(),
    ));
    fs::create_dir(&directory).expect("directory");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    fs::write(directory.join("Cargo.toml"), "[workspace]\nmembers=[]\n").expect("cargo");
    directory
}

#[test]
fn status_warm_startup_is_measured_and_bounded() {
    let repo = fixture();
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let attach = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(&repo)
        .status()
        .expect("attach");
    assert!(attach.success());

    let mut samples = Vec::new();
    for _ in 0..12 {
        let started = Instant::now();
        let output = Command::new(binary)
            .args(["status", "--repo"])
            .arg(&repo)
            .output()
            .expect("status");
        assert!(output.status.success());
        samples.push(started.elapsed());
    }
    samples.sort_unstable();
    let median = samples[samples.len() / 2];
    let p95_index = (samples.len() * 95).div_ceil(100).saturating_sub(1);
    let p95 = samples[p95_index];
    eprintln!(
        "{{\"benchmark\":\"status-startup\",\"samples\":{},\"medianMs\":{},\"p95Ms\":{}}}",
        samples.len(),
        median.as_millis(),
        p95.as_millis()
    );
    assert!(
        median < Duration::from_secs(1),
        "status median was {median:?}"
    );
    assert!(p95 < Duration::from_secs(2), "status p95 was {p95:?}");
    fs::remove_dir_all(repo).expect("cleanup");
}

#[test]
fn observation_medium_fixture_is_measured_once() {
    let repo = fixture();
    let paths: Vec<_> = (0..200)
        .map(|index| format!(".github/workflows/fixture-{index:03}.yml"))
        .collect();
    fs::create_dir_all(repo.join(".github/workflows")).expect("workflow directory");
    for path in &paths {
        fs::write(repo.join(path), "name: synthetic inventory fixture\n").expect("workflow");
    }
    let add = Command::new("git")
        .args(["add", "--force", "--", ".github/workflows", "Cargo.toml"])
        .current_dir(&repo)
        .output()
        .expect("stage inventory fixture");
    assert!(add.status.success(), "{add:?}");
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let attach = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(&repo)
        .output()
        .expect("attach");
    assert!(attach.status.success());
    let warm = Command::new(binary)
        .args(["observe", "--repo"])
        .arg(&repo)
        .output()
        .expect("warm observe");
    assert!(warm.status.success());
    let started = Instant::now();
    let output = Command::new(binary)
        .args(["observe", "--repo"])
        .arg(&repo)
        .output()
        .expect("observe");
    assert!(output.status.success());
    let elapsed = started.elapsed();
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(
        json["ciSurfaces"],
        serde_json::json!(paths),
        "missing tracked inventory"
    );
    assert_eq!(
        json["filesRead"], 1,
        "only Cargo.toml content should be read"
    );
    assert_eq!(json["cacheHit"], false);
    assert!(
        !repo.join(".ai/decisions/observer-snapshot.json").exists(),
        "read-only observe must not persist its cache"
    );
    eprintln!(
        "{{\"benchmark\":\"observation-medium\",\"filesRead\":{},\"elapsedMs\":{}}}",
        json["filesRead"],
        elapsed.as_millis()
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "observation took {elapsed:?}"
    );
    fs::remove_dir_all(repo).expect("cleanup");
}
