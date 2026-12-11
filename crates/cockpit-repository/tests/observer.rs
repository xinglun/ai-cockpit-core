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
    assert!(
        Command::new("git")
            .args(["add", "--", "src.rs", ".github", "tests"])
            .current_dir(&path)
            .status()
            .expect("track fixture sources")
            .success()
    );
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "tracked baseline"
            ])
            .current_dir(&path)
            .status()
            .expect("commit tracked paths")
            .success()
    );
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
    fs::create_dir_all(path.join("node_modules/ignored")).expect("generated cache");
    fs::write(path.join("node_modules/ignored/private.ts"), "generated").unwrap();
    let noisy_snapshot = git
        .snapshot()
        .expect("general snapshot includes working noise");
    assert_ne!(second_snapshot.diff_digest, noisy_snapshot.diff_digest);
    let cached_with_noise = observe_cached(&path, &noisy_snapshot).expect("cache reuse");
    assert!(cached_with_noise.cache_hit);
    assert_eq!(
        cached_with_noise.snapshot_digest,
        cached_again.snapshot_digest
    );

    fs::write(path.join("Cargo.toml"), "[package]\nname='changed'\n")
        .expect("explicit config change");
    let config_refresh = observe_cached(&path, &noisy_snapshot).expect("config refresh");
    assert!(!config_refresh.cache_hit);
    assert_ne!(
        config_refresh.dependency_fingerprint,
        cached_again.dependency_fingerprint
    );
    assert!(observe_cached(&path, &noisy_snapshot).unwrap().cache_hit);
    fs::write(path.join("src.rs"), "fn changed() {}\n").expect("change source");
    let changed_snapshot = git.snapshot().expect("changed snapshot");
    let refreshed = observe_cached(&path, &changed_snapshot).expect("refresh");
    assert!(!refreshed.cache_hit);
    assert!(
        Command::new("git")
            .args(["rm", "-q", "--", ".github/workflows/check.yml"])
            .current_dir(&path)
            .status()
            .expect("stage tracked workflow deletion")
            .success()
    );
    let object = Command::new("git")
        .args(["rev-parse", "HEAD:src.rs"])
        .current_dir(&path)
        .output()
        .unwrap();
    assert!(object.status.success());
    let oid = String::from_utf8(object.stdout).unwrap();
    for reserved in [".AI/security-release.go", "TARGET/payment.py"] {
        assert!(
            Command::new("git")
                .args([
                    "update-index",
                    "--add",
                    "--cacheinfo",
                    &format!("100644,{},{}", oid.trim(), reserved)
                ])
                .current_dir(&path)
                .status()
                .unwrap()
                .success()
        );
    }
    let (_, removed, changes) = cockpit_repository::observe_project_profile(&path).unwrap();
    assert!(changes.contains(".github/workflows/check.yml"));
    assert!(removed.ci_surfaces.is_empty());
    assert!(
        !changes
            .iter()
            .any(|path| path.starts_with(".AI/") || path.starts_with("TARGET/"))
    );
    assert!(!removed.languages.contains(&LanguageSignal::Go));
    fs::remove_dir_all(path).expect("cleanup");
}
