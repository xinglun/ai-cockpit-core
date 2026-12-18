#![cfg(unix)]

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

const RUNNER: &str = "target/release/cockpit-process-observer-test-runner";
const RUNNER_ENV: &str = "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER";

fn source_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn compile_probe(folder: &Path) -> PathBuf {
    let compiler = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let probe = folder.join("probe");
    let output = Command::new(compiler)
        .arg("--edition=2024")
        .arg(
            source_root()
                .join("crates/cockpit-cli/tests/common/coverage/observer_compatibility_probe.rs"),
        )
        .arg("-o")
        .arg(&probe)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    probe
}

fn write_file(root: &Path, relative: &str, contents: &str) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

#[test]
fn native_package_gate_retains_cold_runner_and_config_resolution() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let probe = compile_probe(root);
    let rustc = root.join("rustc");
    let cargo = root.join("cargo");
    fs::copy(&probe, &rustc).unwrap();
    fs::copy(&probe, &cargo).unwrap();

    let repository = root.join("repository");
    fs::create_dir_all(&repository).unwrap();
    let repository = repository
        .canonicalize()
        .expect("canonical fixture repository");
    fs::create_dir_all(repository.join("src")).unwrap();
    fs::write(
        repository.join("Cargo.toml"),
        "[package]\nname = \"fixture-package\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    fs::write(repository.join("src/lib.rs"), "pub fn fixture() {}\n").unwrap();
    let lock = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(&repository)
        .output()
        .unwrap();
    assert!(lock.status.success(), "{lock:?}");
    let cargo_metadata = Command::new("cargo")
        .args([
            "metadata",
            "--locked",
            "--offline",
            "--format-version",
            "1",
            "--no-deps",
        ])
        .current_dir(&repository)
        .output()
        .unwrap();
    assert!(cargo_metadata.status.success(), "{cargo_metadata:?}");
    let runner = repository.join(RUNNER);
    fs::create_dir_all(runner.parent().unwrap()).unwrap();
    fs::copy(
        env!("CARGO_BIN_EXE_cockpit-process-observer-test-runner"),
        &runner,
    )
    .unwrap();
    let runner_digest = hex::encode(Sha256::digest(fs::read(&runner).unwrap()));
    let metadata = root.join("workspace-metadata.json");
    fs::write(&metadata, &cargo_metadata.stdout).unwrap();

    let lock = root.join("observer.lock");
    for (case, blocked) in [
        ("default", None),
        ("other-target", None),
        ("host-runner", Some("configured Cargo target runner")),
        ("included-runner", Some("configured Cargo target runner")),
        (
            "optional-directory",
            Some("included Cargo configuration is missing or not a regular file"),
        ),
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        (
            "oversized-observer",
            Some("pinned process observer is not a bounded regular executable"),
        ),
    ] {
        let home = root.join(case);
        fs::create_dir_all(&home).unwrap();
        match case {
            "other-target" => write_file(
                &home,
                "config.toml",
                "[target.'cfg(windows)']\nrunner = \"unrelated-test-runner\"\n",
            ),
            "host-runner" => write_file(
                &home,
                "config.toml",
                "[target.'cfg(unix)']\nrunner = \"unrelated-test-runner\"\n",
            ),
            "included-runner" => {
                write_file(&home, "config.toml", "include = [\"nested/first.toml\"]\n");
                write_file(
                    &home,
                    "nested/first.toml",
                    "include = [\"../runner.toml\"]\n",
                );
                write_file(
                    &home,
                    "runner.toml",
                    "[target.'cfg(unix)']\nrunner = \"unrelated-test-runner\"\n",
                );
            }
            "optional-directory" => {
                fs::create_dir(home.join("not-a-config.toml")).unwrap();
                write_file(
                    &home,
                    "config.toml",
                    "include = [{ path = \"not-a-config.toml\", optional = true }]\n",
                );
            }
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            "oversized-observer" => fs::OpenOptions::new()
                .write(true)
                .open(&runner)
                .unwrap()
                .set_len(64 * 1024 * 1024 + 1)
                .unwrap(),
            _ => {}
        }
        let report = root.join(format!("{case}.json"));
        let marker = root.join(format!("{case}.log"));
        let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__workspace-package-tests", "--repo"])
            .arg(&repository)
            .args(["--metadata"])
            .arg(&metadata)
            .args(["--cargo"])
            .arg(&cargo)
            .args(["--report"])
            .arg(&report)
            .current_dir(&repository)
            .env("CARGO_HOME", &home)
            .env("RUSTC", &rustc)
            .env("EXPECTED_RUNNER", &runner)
            .env(RUNNER_ENV, &runner)
            .env("AI_COCKPIT_PROCESS_OBSERVER_RUNNER_SHA256", &runner_digest)
            .env("PACKAGE_LOG", &marker)
            .env("PACKAGE_METADATA", &metadata)
            .env("WORKSPACE_TEST_WORKERS", "1")
            .env("WORKSPACE_TEST_THREADS", "4")
            .env("WORKSPACE_TEST_TIMEOUT_SECONDS", "30")
            .env("AI_COCKPIT_PROCESS_OBSERVER_LOCK", &lock)
            .env(
                "AI_COCKPIT_WARNING_RUNNER_BIN",
                env!("CARGO_BIN_EXE_ai-cockpit"),
            )
            .env_remove("AI_COCKPIT_VERIFICATION_RECEIPT")
            .env_remove("AI_COCKPIT_VERIFICATION_ORCHESTRATION")
            .env_remove("AI_COCKPIT_VERIFICATION_REPOSITORY")
            .env_remove("CARGO_TARGET_DIR")
            .output()
            .unwrap();
        let report: Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
        if let Some(diagnostic) = blocked {
            assert_eq!(output.status.code(), Some(1), "{case}: {output:?}");
            assert_eq!(report["state"], "failed", "{case}: {report}");
            assert_eq!(report["failurePhase"], "runner_setup", "{case}: {report}");
            let details = report["failureDiagnosticTail"].as_str().unwrap();
            assert!(details.contains(diagnostic), "{case}: {details}");
            if case == "included-runner" {
                assert!(details.contains("runner.toml"), "{details}");
            }
            assert!(!marker.exists(), "a rejected configuration launched {case}");
        } else {
            assert!(output.status.success(), "{case}: {output:?}; {report}");
            assert_eq!(report["state"], "passed", "{case}: {report}");
            assert_eq!(
                report["executed"],
                json!(["fixture-package"]),
                "{case}: {report}"
            );
            assert!(fs::metadata(marker).unwrap().len() > 0, "{case}");
        }
    }
}

fn wait_for_marker(marker: &Path) {
    let deadline = Instant::now() + Duration::from_secs(4);
    while !marker.exists() {
        assert!(
            Instant::now() < deadline,
            "missing marker: {}",
            marker.display()
        );
        thread::sleep(Duration::from_millis(10));
    }
}

struct OwnedChild(Child);

impl OwnedChild {
    fn run(command: &mut Command) -> Self {
        Self(command.spawn().unwrap())
    }

    fn wait(mut self) -> ExitStatus {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < deadline, "benign probe did not exit");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for OwnedChild {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

struct ReleaseMarker(PathBuf);

impl ReleaseMarker {
    fn release(&self) {
        fs::write(&self.0, b"release\n").unwrap();
    }
}

impl Drop for ReleaseMarker {
    fn drop(&mut self) {
        let _ = fs::write(&self.0, b"release\n");
    }
}

#[test]
fn native_observer_runs_ordinary_peers_together_and_blocks_each_sensitive_probe() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let probe = compile_probe(root);
    let runner = env!("CARGO_BIN_EXE_cockpit-process-observer-test-runner");
    let ordinary = root.join("ordinary-hold-0123456789abcdef");
    let parallel = root.join("ordinary-parallel-0123456789abcdef");
    fs::copy(&probe, &ordinary).unwrap();
    fs::copy(&probe, &parallel).unwrap();

    for name in ["cockpit_verification", "collaboration_scenario_matrix"] {
        let route = root.join(name);
        fs::create_dir(&route).unwrap();
        let lock = route.join("observer.lock");
        let release = ReleaseMarker(route.join("ordinary-release"));
        let sensitive = route.join(format!("{name}-probe-0123456789abcdef"));
        fs::copy(&probe, &sensitive).unwrap();
        let invocation = |target: &Path, label: &str| {
            let mut command = Command::new(runner);
            command
                .arg(target)
                .env("PATH", root)
                .env("PROBE_STARTED", route.join(format!("{label}-started")))
                .env("PROBE_RELEASE", &release.0)
                .env("AI_COCKPIT_PROCESS_OBSERVER_LOCK", &lock)
                .env_remove("CARGO_TARGET_DIR");
            command
        };
        let ordinary_child = OwnedChild::run(&mut invocation(&ordinary, "ordinary"));
        wait_for_marker(&route.join("ordinary-started"));
        let parallel_child = OwnedChild::run(&mut invocation(&parallel, "parallel"));
        wait_for_marker(&route.join("parallel-started"));
        assert!(parallel_child.wait().success());

        let mut sensitive_child =
            OwnedChild::run(invocation(&sensitive, "sensitive").stderr(Stdio::piped()));
        let mut stderr = BufReader::new(sensitive_child.0.stderr.take().unwrap());
        let mut diagnostic = String::new();
        stderr.read_line(&mut diagnostic).unwrap();
        assert!(diagnostic.starts_with("serializing process-observer test target:"));
        thread::sleep(Duration::from_millis(100));
        let started = route.join("sensitive-started");
        assert!(
            !started.exists(),
            "{name} overlapped the ordinary shared lock"
        );
        release.release();
        assert!(ordinary_child.wait().success());
        assert!(sensitive_child.wait().success());
        assert!(
            started.exists(),
            "{name} failed to run once the lock was released"
        );
    }
}
