use cockpit_git::GitRepository;
use cockpit_repository::{BuildSystem, LanguageSignal, observe, observe_cached};
use std::{
    fs,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static NEXT_REPOSITORY_ID: AtomicU64 = AtomicU64::new(0);

#[test]
fn observer_detects_rust_and_cargo_without_rescanning_per_checker() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "cockpit-observer-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(path.join("tests")).expect("directories");
    fs::write(
        path.join("Cargo.toml"),
        "[package]\nname='fixture'\nversion='0.1.0'\nedition='2024'\n",
    )
    .expect("cargo");
    fs::write(path.join("src.rs"), "fn main() {}\n").expect("source");
    fs::create_dir_all(path.join(".github/workflows")).expect("workflows");
    fs::write(path.join(".github/workflows/check.yml"), "name: test\n").expect("CI");
    for index in 0..16 {
        for extension in ["rs", "py", "js"] {
            fs::write(
                path.join(format!("tests/auth_release_{index}.{extension}")),
                "",
            )
            .expect("duplicate observation signal");
        }
    }
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&path)
        .status()
        .expect("git init");
    let git = GitRepository::discover(&path).expect("discover");
    let snapshot = git.snapshot().expect("snapshot");
    let observation = observe(&path, &snapshot).expect("observe");
    assert_eq!(
        observation.languages,
        [
            LanguageSignal::JavaScript,
            LanguageSignal::Python,
            LanguageSignal::Rust,
        ]
    );
    #[cfg(unix)]
    {
        assert_eq!(observation.test_roots, ["tests/**"]);
        assert_eq!(observation.ci_surfaces, [".github/workflows/check.yml"]);
    }
    assert_eq!(observation.critical_domains, ["identity", "release"]);
    assert!(observation.build_systems.contains(&BuildSystem::Cargo));
    assert_eq!(observation.snapshot_digest.as_str().len(), 71);
    cockpit_repository::attach(&path).expect("attach for cache");
    let attached_snapshot = git.snapshot().expect("attached snapshot");
    let cached = observe_cached(&path, &attached_snapshot).expect("cached observation");
    assert!(!cached.cache_hit);
    let second_snapshot = git.snapshot().expect("second snapshot");
    let cached_again = observe_cached(&path, &second_snapshot).expect("cache hit");
    assert!(cached_again.cache_hit);
    fs::write(path.join("src.rs"), "fn changed() {}\n").expect("change source");
    let changed_snapshot = git.snapshot().expect("changed snapshot");
    let refreshed = observe_cached(&path, &changed_snapshot).expect("refresh");
    assert!(!refreshed.cache_hit);
    fs::remove_dir_all(path).expect("cleanup");
}
