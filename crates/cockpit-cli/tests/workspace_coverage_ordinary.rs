use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

#[cfg(target_os = "linux")]
#[path = "common/coverage/fixture.rs"]
mod coverage_fixture;

const CLI: &str = env!("CARGO_BIN_EXE_ai-cockpit");

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn write_json(path: &Path, value: &Value) {
    fs::write(path, serde_json::to_vec(value).unwrap()).unwrap();
}

fn passed(output: &Output) {
    assert!(output.status.success(), "{output:?}");
}

#[path = "common/coverage/local_test_environment.rs"]
mod local_test_environment;
use local_test_environment::isolate as isolated;

#[cfg(target_os = "linux")]
mod package_gate {
    use super::*;
    use std::path::PathBuf;

    use super::coverage_fixture::{Fixture, grouped, metadata};

    fn run_native_inventory(
        fixture: &Fixture,
        name: &str,
        mut metadata: Value,
        mode: &str,
        workers: &str,
        timeout: &str,
    ) -> (Output, PathBuf) {
        let repo = fixture.directory.path();
        let dir = repo.join(format!("native-{name}"));
        fs::create_dir(&dir).unwrap();
        let package_b = dir.join("Cargo.toml");
        fs::write(
            &package_b,
            "[package]\nname = \"package-b\"\nversion = \"1.0.0\"\n",
        )
        .unwrap();
        metadata["packages"][0]["id"] = json!("package-b");
        metadata["packages"][0]["manifest_path"] = json!(package_b);
        metadata["packages"][2]["id"] = json!("package-a");
        if metadata["packages"][2]["manifest_path"].is_null() {
            let package_a = dir.join("package-a");
            fs::create_dir(&package_a).unwrap();
            let manifest = package_a.join("Cargo.toml");
            fs::write(
                &manifest,
                "[package]\nname = \"package-a\"\nversion = \"1.0.0\"\n",
            )
            .unwrap();
            metadata["packages"][2]["manifest_path"] = json!(manifest);
        }
        metadata["workspace_members"] = json!(["package-a", "package-b"]);
        let current = dir.join("current-metadata.json");
        write_json(&current, &metadata);
        let output = isolated(&mut Command::new(CLI))
            .args(["__workspace-package-tests", "--repo"])
            .arg(repo)
            .arg("--cargo")
            .arg(repo.join("cargo-probe"))
            .arg("--report")
            .arg(dir.join("report.json"))
            .args([
                "--workers",
                workers,
                "--test-threads",
                if mode == "reverse" { "2" } else { "1" },
                "--timeout-seconds",
                timeout,
            ])
            .env("COVERAGE_CURRENT_METADATA", current)
            .env("COVERAGE_METADATA_CALL", dir.join("metadata-call"))
            .env("COVERAGE_CASE", mode)
            .env("COVERAGE_NATIVE_CARGO", "1")
            .env("COVERAGE_CALLS", dir.join("calls"))
            .env_remove(&fixture.runner_variable)
            .output()
            .unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("metadata-call")).unwrap(),
            "metadata\t--locked\t--format-version\t1\t--no-deps"
        );
        (output, dir)
    }

    #[test]
    fn serial_and_reverse_completion_preserve_package_order_in_reports() {
        let fixture = Fixture::new();
        for (name, workers, expected_calls) in [
            ("serial", "1", ["package-a", "package-b"]),
            ("reverse", "2", ["package-b", "package-a"]),
        ] {
            let (out, dir) = run_native_inventory(&fixture, name, metadata(), name, workers, "900");
            passed(&out);
            let calls = fs::read_to_string(dir.join("calls")).unwrap();
            assert_eq!(
                calls
                    .lines()
                    .map(|row| coverage_fixture::native_test_invocation(row).0)
                    .collect::<Vec<_>>(),
                expected_calls
            );
            let report = read_json(&dir.join("report.json"));
            assert_eq!(report["state"], "passed");
            assert_eq!(report["planned"], json!(["package-a", "package-b"]));
            assert_eq!(report["executed"], report["planned"]);
            assert_eq!(report["executedByCoverageRunner"], report["planned"]);
            assert_eq!(report["executedByHostedRuntime"], json!([]));
        }
    }

    #[test]
    fn package_failures_publish_the_original_diagnostics() {
        let fixture = Fixture::new();
        let metadata = metadata();
        for (mode, code) in [("diagnostic", 17), ("failure", 1)] {
            let (output, dir) =
                run_native_inventory(&fixture, mode, metadata.clone(), mode, "1", "900");
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            let calls = fs::read_to_string(dir.join("calls")).unwrap();
            assert_eq!(
                calls
                    .lines()
                    .map(|row| coverage_fixture::native_test_invocation(row).0)
                    .collect::<Vec<_>>(),
                ["package-a"]
            );
            let report = read_json(&dir.join("report.json"));
            assert_eq!(report["state"], "failed");
            assert_eq!(report["failurePhase"], "package_test");
            assert_eq!(report["failedPackage"], "package-a");
            assert_eq!(report["failedExitCode"], code);
            assert_eq!(report["executed"], json!([]));
            assert_eq!(report["omitted"], json!(["package-a", "package-b"]));
            if mode == "diagnostic" {
                let diagnostic = report["failureDiagnosticTail"].as_str().unwrap();
                assert!(
                    diagnostic.contains("oversized_reference_inventory"),
                    "{diagnostic}"
                );
                assert!(
                    diagnostic.contains("assertion failed: package fixture failure"),
                    "{diagnostic}"
                );
                assert_eq!(
                    String::from_utf8_lossy(&output.stderr).trim_end(),
                    diagnostic.trim_end()
                );
            }
        }
    }

    #[test]
    fn deadline_reports_timeout_and_omits_unexecuted_packages() {
        let fixture = Fixture::new();
        let (output, dir) =
            run_native_inventory(&fixture, "timeout", metadata(), "sleep", "1", "1");
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let report = read_json(&dir.join("report.json"));
        assert_eq!(report["state"], "failed");
        assert_eq!(report["failedPackage"], "package-a");
        assert_eq!(report["failedExitCode"], 124);
        assert_eq!(report["executed"], json!([]));
        assert_eq!(report["omitted"], json!(["package-a", "package-b"]));
        assert_eq!(report["processesSpawned"], 1);
        assert_eq!(report["groups"][0]["timedOut"], true);
    }

    #[test]
    fn a_failed_worker_drains_its_sibling_and_skips_the_next_package() {
        let fixture = Fixture::new();
        let mut m = metadata();
        m["packages"].as_array_mut().unwrap().push(json!({"name":"package-c","source":null,"targets":[{"name":"package_c","kind":["lib"],"test":true}]}));
        let repo = fixture.directory.path();
        let native = repo.join("native-drain");
        let scratch = native.join("scratch");
        let target = native.join("cargo-target");
        fs::create_dir_all(&scratch).unwrap();
        fs::create_dir(&target).unwrap();
        fs::write(target.join("retained-cache"), b"existing Cargo cache").unwrap();
        fs::write(scratch.join("unrelated"), b"keep").unwrap();

        let mut native_metadata = m.clone();
        let mut members = Vec::new();
        for package in native_metadata["packages"].as_array_mut().unwrap() {
            if !package["source"].is_null() {
                continue;
            }
            let name = package["name"].as_str().unwrap().to_owned();
            let dir = repo.join(&name);
            fs::create_dir(&dir).unwrap();
            let manifest = dir.join("Cargo.toml");
            fs::write(
                &manifest,
                format!("[package]\nname = {name:?}\nversion = \"1.0.0\"\n"),
            )
            .unwrap();
            members.push(name.clone());
            package["id"] = json!(name);
            package["manifest_path"] = json!(manifest);
        }
        native_metadata["workspace_members"] = json!(members);
        let inventory = native.join("metadata.json");
        write_json(&inventory, &native_metadata);
        let output = isolated(&mut Command::new(CLI))
            .args(["__workspace-package-tests", "--repo"])
            .arg(repo)
            .arg("--cargo")
            .arg(repo.join("cargo-probe"))
            .arg("--report")
            .arg(native.join("report.json"))
            .args([
                "--workers",
                "2",
                "--test-threads",
                "1",
                "--timeout-seconds",
                "30",
            ])
            .env("COVERAGE_CURRENT_METADATA", &inventory)
            .env("COVERAGE_METADATA_CALL", native.join("metadata-call"))
            .env("COVERAGE_CASE", "native-drain")
            .env("COVERAGE_CALLS", native.join("calls"))
            .env("CARGO_TARGET_DIR", &target)
            .env("TMPDIR", &scratch)
            .env_remove(&fixture.runner_variable)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(
            fs::read_to_string(native.join("metadata-call")).unwrap(),
            "metadata\t--locked\t--format-version\t1\t--no-deps"
        );
        let report = read_json(&native.join("report.json"));
        assert_eq!(report["executedByHostedRuntime"], json!([]));
        assert_eq!(report["executedByCoverageRunner"], json!(["package-b"]));
        assert_eq!(report["processesSpawned"], 2);
        assert_eq!(report["groups"][2]["package"], "package-c");
        assert_eq!(report["groups"][2]["state"], "blocked");
        assert_eq!(report["groups"][2]["exitCode"], Value::Null);
        assert_drained_packages(output, &native, "blocked");
        assert_eq!(
            fs::read(target.join("retained-cache")).unwrap(),
            b"existing Cargo cache"
        );
        let scratch_entries: Vec<_> = fs::read_dir(scratch)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(scratch_entries, ["unrelated"]);
    }

    fn assert_drained_packages(out: Output, dir: &Path, skipped_state: &str) {
        assert!(!out.status.success(), "{out:?}");
        let calls = fs::read_to_string(dir.join("calls")).unwrap();
        let mut packages: Vec<_> = calls
            .lines()
            .map(|row| coverage_fixture::native_test_invocation(row).0)
            .collect();
        packages.sort_unstable();
        assert_eq!(packages, ["package-a", "package-b"]);
        assert!(dir.join("calls.finished").is_file());
        let pid = fs::read_to_string(dir.join("calls.running")).unwrap();
        assert!(
            !Command::new("kill")
                .arg("-0")
                .arg(pid)
                .output()
                .unwrap()
                .status
                .success()
        );
        let report = read_json(&dir.join("report.json"));
        assert_eq!(report["state"], "failed");
        assert_eq!(report["failedPackage"], "package-a");
        assert_eq!(report["failedExitCode"], 17);
        assert_eq!(report["executed"], json!(["package-b"]));
        assert_eq!(report["omitted"], json!(["package-a", "package-c"]));
        assert_eq!(
            report["groups"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|group| group["state"] == skipped_state)
                .count(),
            1
        );
    }

    #[test]
    fn incomplete_or_inconsistent_inventory_stops_before_any_group() {
        let fixture = Fixture::new();
        let initial = grouped(fixture.directory.path());
        let (out, control) = run_native_inventory(
            &fixture,
            "valid",
            initial.clone(),
            "native-inventory",
            "1",
            "900",
        );
        passed(&out);
        let report = read_json(&control.join("report.json"));
        assert_eq!(report["state"], "passed");
        assert_eq!(report["executed"], json!(["package-a", "package-b"]));
        assert_eq!(report["groups"].as_array().unwrap().len(), 6);
        assert_eq!(
            fs::read_to_string(control.join("calls"))
                .unwrap()
                .lines()
                .count(),
            6
        );

        for (name, diagnostic) in [
            ("missing_targets", "complete metadata target inventory"),
            ("empty_targets", "complete metadata target inventory"),
            (
                "duplicate_target",
                "metadata target inventory has duplicate targets",
            ),
            ("unknown_kind", "metadata has an unsupported target kind"),
            ("bad_test_flag", "metadata target test flag is invalid"),
            (
                "required_feature",
                "required-feature target selection cannot be proven",
            ),
            ("disabled_only", "package has no selected test groups"),
            (
                "inconsistent_manifest",
                "target test/bench flags disagree with metadata",
            ),
        ] {
            let mut m = initial.clone();
            let package = &mut m["packages"][2];
            let targets = package["targets"].as_array_mut().unwrap();
            match name {
                "missing_targets" => {
                    package.as_object_mut().unwrap().remove("targets");
                }
                "empty_targets" => targets.clear(),
                "duplicate_target" => targets.push(targets[0].clone()),
                "unknown_kind" => targets[0]["kind"] = json!(["future-kind"]),
                "bad_test_flag" => targets[0]["test"] = json!("false"),
                "required_feature" => {
                    targets[0]["required-features"] = json!(["not-proven-enabled"])
                }
                "disabled_only" => targets.retain(|target| target["name"] == "disabled"),
                "inconsistent_manifest" => {
                    targets.push(json!({"name":"missing-declaration","kind":["test"],"test":false}))
                }
                _ => unreachable!(),
            }
            let (out, native) =
                run_native_inventory(&fixture, name, m, "native-inventory", "1", "900");
            assert_eq!(out.status.code(), Some(1), "{name}: {out:?}");
            let report = read_json(&native.join("report.json"));
            assert_eq!(report["state"], "failed");
            assert_eq!(report["failurePhase"], "runner_setup");
            assert_eq!(report["planned"], json!([]));
            assert_eq!(report["executed"], json!([]));
            assert_eq!(report["groups"], json!([]));
            let tail = report["failureDiagnosticTail"].as_str().unwrap();
            assert!(tail.contains(diagnostic), "{name}: {tail}");
            assert!(!native.join("calls").exists(), "{name}: {report}");
        }
    }
}

#[path = "common/coverage/two_packages.rs"]
mod two_packages;

#[test]
fn ordinary_full_and_subset_execute_the_packages_named_in_their_reports() {
    let directory = tempfile::tempdir().unwrap();
    let repo = directory.path();
    two_packages::create(repo);
    let run = |report: &str, options: &[&str]| {
        let mut command = Command::new(CLI);
        let output = isolated(&mut command)
            .current_dir(repo)
            .env("CARGO_TARGET_DIR", repo.join("target"))
            .env("CARGO_NET_OFFLINE", "true")
            .env("WORKSPACE_TEST_WORKERS", "1")
            .arg("__workspace-package-tests")
            .arg("--repo")
            .arg(repo)
            .arg("--report")
            .arg(report)
            .args(options)
            .output()
            .unwrap();
        passed(&output);
        read_json(&repo.join(report))
    };
    let full = run("full.json", &[]);
    assert_eq!(full["state"], "passed");
    assert_eq!(full["complete"], true);
    assert_eq!(full["coverage"], "workspace_complete");
    assert_eq!(full["planned"], json!(["alpha", "beta"]));
    assert_eq!(full["executed"], full["planned"]);

    write_json(
        &repo.join("impact.json"),
        &json!({
            "mode":"incremental","changedPaths":[{"path":"alpha/src/lib.rs","kind":"modified"}],"receiptDigest":"synthetic-development-plan"
        }),
    );
    let plan = run("plan.json", &["--impact", "impact.json"]);
    assert_eq!(plan["selectedPackages"], json!(["alpha"]));
    let subset = run(
        "subset.json",
        &["--impact", "impact.json", "--plan", "plan.json"],
    );
    assert_eq!(subset["state"], "partial");
    assert_eq!(subset["coverage"], "development_partial");
    assert_eq!(subset["complete"], false);
    assert_eq!(subset["planned"], json!(["alpha"]));
    assert_eq!(subset["executed"], subset["planned"]);
    assert_eq!(subset["omitted"], json!(["beta"]));
    let canonical = read_json(Path::new(subset["canonicalReport"].as_str().unwrap()));
    assert_eq!(canonical["state"], "passed");
    assert_eq!(canonical["executed"], subset["executed"]);
}

#[test]
fn ordinary_failed_selection_replaces_prior_success_before_explicit_full_retry() {
    let directory = tempfile::tempdir().unwrap();
    let repo = directory.path();
    two_packages::create(repo);
    for package in ["alpha", "beta"] {
        fs::write(
            repo.join(package).join("src/lib.rs"),
            r#"
#[test]
fn run_fixture() {
    let name = env!("CARGO_PKG_NAME");
    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    std::fs::write(workspace.join(format!("{name}.ran")), name).unwrap();
    assert!(
        name != "alpha" || !workspace.join("fail-alpha").exists(),
        "isolated alpha assertion failed"
    );
}
"#,
        )
        .unwrap();
    }
    write_json(
        &repo.join("impact.json"),
        &json!({
            "mode": "incremental",
            "changedPaths": [{"path":"alpha/src/lib.rs","kind":"modified"}],
            "receiptDigest": "isolated-development-input"
        }),
    );
    let run = |report: &str, options: &[&str]| {
        let mut command = Command::new(CLI);
        isolated(&mut command)
            .current_dir(repo)
            .env("CARGO_TARGET_DIR", repo.join("target"))
            .env("CARGO_NET_OFFLINE", "true")
            .env("WORKSPACE_TEST_WORKERS", "1")
            .arg("__workspace-package-tests")
            .arg("--repo")
            .arg(repo)
            .args(["--report", report])
            .args(options)
            .output()
            .unwrap()
    };
    passed(&run("plan.json", &["--impact", "impact.json"]));
    let plan = read_json(&repo.join("plan.json"));
    assert_eq!(plan["selectedPackages"], json!(["alpha"]));

    let selection = ["--impact", "impact.json", "--plan", "plan.json"];
    passed(&run("selection.json", &selection));
    let previous = read_json(&repo.join("selection.json"));
    assert_eq!(previous["state"], "partial");
    assert_eq!(previous["executed"], json!(["alpha"]));
    let canonical_path = repo.join("selection.canonical.json");
    assert_eq!(
        previous["canonicalReport"],
        json!(
            canonical_path
                .canonicalize()
                .expect("canonical coverage report")
        )
    );
    assert_eq!(read_json(&canonical_path)["state"], "passed");
    assert_eq!(fs::read_to_string(repo.join("alpha.ran")).unwrap(), "alpha");
    assert!(!repo.join("beta.ran").exists());
    fs::remove_file(repo.join("alpha.ran")).unwrap();

    fs::write(repo.join("fail-alpha"), "").unwrap();
    let failed = run("selection.json", &selection);
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    assert_eq!(fs::read_to_string(repo.join("alpha.ran")).unwrap(), "alpha");
    assert!(!repo.join("beta.ran").exists());
    let report = read_json(&repo.join("selection.json"));
    assert_eq!(report["state"], "failed");
    assert_eq!(report["complete"], false);
    assert_eq!(report["planned"], json!(["alpha"]));
    assert_eq!(report["omitted"], json!(["beta"]));
    assert_eq!(report["executed"], json!([]));
    assert_eq!(report["metadataDigest"], plan["metadataDigest"]);
    assert_eq!(report["impactReceiptDigest"], plan["impactReceiptDigest"]);
    let diagnostic = report["diagnostic"].as_str().unwrap();
    assert!(diagnostic.contains("canonical selected package coverage failed"));
    assert!(
        diagnostic.contains("isolated alpha assertion failed"),
        "{diagnostic}"
    );
    assert!(report.get("canonicalReport").is_none());
    let canonical = read_json(&canonical_path);
    assert_eq!(canonical["state"], "failed");
    assert_eq!(canonical["planned"], json!(["alpha"]));
    assert_eq!(canonical["groups"][0]["state"], "failed");

    fs::remove_file(repo.join("fail-alpha")).unwrap();
    fs::remove_file(repo.join("alpha.ran")).unwrap();
    passed(&run("retry.json", &[]));
    let retry = read_json(&repo.join("retry.json"));
    assert_eq!(retry["state"], "passed");
    assert_eq!(retry["complete"], true);
    assert_eq!(retry["coverage"], "workspace_complete");
    assert_eq!(retry["planned"], json!(["alpha", "beta"]));
    assert_eq!(retry["executed"], retry["planned"]);
    for package in ["alpha", "beta"] {
        assert_eq!(
            fs::read_to_string(repo.join(format!("{package}.ran"))).unwrap(),
            package
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn native_coverage_reaps_completed_tests_and_preserves_the_failure_report() {
    let directory = tempfile::tempdir().unwrap();
    let repo = directory.path();
    two_packages::create(repo);
    let source = repo.join("alpha/src/lib.rs");
    let pid_file = repo.join("alpha/fixture.pid");
    for (code, state) in [(17, "failed"), (0, "passed")] {
        fs::write(
            &source,
            format!(
                r#"
#[test]
fn fixture_exits() {{
    let pid_file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixture.pid");
    std::fs::write(pid_file, std::process::id().to_string()).unwrap();
    std::io::Write::write_all(&mut std::io::stderr(), b"ordinary coverage fixture diagnostic\n").unwrap();
    std::process::exit({code});
}}
"#
            ),
        )
        .unwrap();
        let report_path = repo.join(format!("{state}.json"));
        let output = isolated(&mut Command::new(CLI))
            .current_dir(repo)
            .env("CARGO_TARGET_DIR", repo.join("target"))
            .env("CARGO_NET_OFFLINE", "true")
            .env("WORKSPACE_TEST_WORKERS", "1")
            .args(["__workspace-package-tests", "--repo"])
            .arg(repo)
            .arg("--report")
            .arg(&report_path)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(i32::from(code != 0)),
            "{output:?}"
        );
        let pid = fs::read_to_string(&pid_file)
            .unwrap()
            .parse::<u32>()
            .unwrap();
        assert!(
            !Path::new("/proc").join(pid.to_string()).exists(),
            "fixture test process {pid} remained after the report"
        );
        fs::remove_file(&pid_file).unwrap();
        let report = read_json(&report_path);
        assert_eq!(report["state"], state);
        assert_eq!(report["planned"], json!(["alpha", "beta"]));
        assert_eq!(report["executedByHostedRuntime"], json!([]));
        assert_eq!(report["groups"].as_array().unwrap().len(), 2);
        assert_eq!(report["groups"][1]["package"], "beta");
        assert_eq!(
            report["groups"][1]["state"],
            if code == 0 { "passed" } else { "blocked" }
        );
        assert_eq!(report["processesSpawned"], if code == 0 { 2 } else { 1 });
        let alpha = &report["groups"][0];
        assert_eq!(alpha["package"], "alpha");
        assert_eq!(alpha["state"], state);
        assert_eq!(alpha["exitCode"], code);
        assert_eq!(alpha["timedOut"], false);
        if code == 0 {
            assert_eq!(report["complete"], true);
            assert_eq!(report["executed"], report["planned"]);
            assert_eq!(report["omitted"], json!([]));
            assert!(alpha["diagnostic"].is_null());
        } else {
            assert_eq!(report["complete"], false);
            assert_eq!(report["executed"], json!([]));
            assert_eq!(report["omitted"], report["planned"]);
            assert_eq!(report["failedPackage"], "alpha");
            assert_eq!(report["failedExitCode"], code);
            assert_eq!(report["failurePhase"], "package_test");
            assert_eq!(alpha["diagnostic"], report["failureDiagnosticTail"]);
            let diagnostic = report["failureDiagnosticTail"].as_str().unwrap();
            assert!(
                diagnostic.contains("ordinary coverage fixture diagnostic"),
                "{report}"
            );
            assert_eq!(
                String::from_utf8_lossy(&output.stderr).trim_end(),
                diagnostic.trim_end()
            );
        }
    }
}

#[test]
fn native_coverage_filters_unselected_targets_and_reports_groups_in_plan_order() {
    let directory = tempfile::tempdir().unwrap();
    let repo = directory.path();
    two_packages::create(repo);
    fs::write(
        repo.join("Cargo.toml"),
        "[workspace]\nresolver = \"2\"\nmembers = [\"beta\", \"alpha\"]\n",
    )
    .unwrap();
    let alpha = repo.join("alpha");
    let manifest = alpha.join("Cargo.toml");
    let mut contents = fs::read_to_string(&manifest).unwrap();
    contents.push_str(
        "\n[[test]]\nname = \"zeta\"\n\n[[test]]\nname = \"first\"\n\n[[test]]\nname = \"disabled\"\ntest = false\nbench = false\n",
    );
    fs::write(manifest, contents).unwrap();
    fs::create_dir(alpha.join("tests")).unwrap();
    for name in ["zeta", "first"] {
        fs::write(
            alpha.join(format!("tests/{name}.rs")),
            "#[test] fn fixture_passes() {}\n",
        )
        .unwrap();
    }
    fs::write(
        alpha.join("tests/disabled.rs"),
        "#[test] fn fixture_is_not_selected() { panic!(\"disabled target ran\"); }\n",
    )
    .unwrap();
    fs::write(alpha.join("build.rs"), "fn main() {}\n").unwrap();

    let report_path = repo.join("coverage.json");
    let output = isolated(&mut Command::new(CLI))
        .current_dir(repo)
        .env("CARGO_TARGET_DIR", repo.join("target"))
        .env("CARGO_NET_OFFLINE", "true")
        .env("WORKSPACE_TEST_WORKERS", "1")
        .args(["__workspace-package-tests", "--repo"])
        .arg(repo)
        .arg("--report")
        .arg(&report_path)
        .output()
        .unwrap();
    passed(&output);

    let report = read_json(&report_path);
    assert_eq!(report["state"], "passed");
    assert_eq!(report["complete"], true);
    assert_eq!(report["planned"], json!(["alpha", "beta"]));
    assert_eq!(report["executed"], report["planned"]);
    assert_eq!(report["executedByCoverageRunner"], report["planned"]);
    assert_eq!(report["executedByHostedRuntime"], json!([]));
    assert_eq!(report["omitted"], json!([]));

    let groups: Vec<_> = report["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| {
            assert_eq!(group["state"], "passed");
            json!([group["id"], group["args"]])
        })
        .collect();
    assert_eq!(
        groups,
        json!([
            ["alpha/lib/alpha", ["--lib"]],
            ["alpha/test/first", ["--test", "first"]],
            ["alpha/test/zeta", ["--test", "zeta"]],
            ["beta/lib/beta", ["--lib"]]
        ])
        .as_array()
        .unwrap()
        .as_slice()
    );
    let excluded: Vec<_> = report["targetInventory"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|target| target["selected"] == false)
        .map(|target| {
            json!([
                target["package"],
                target["kind"],
                target["name"],
                target["reason"]
            ])
        })
        .collect();
    assert_eq!(
        excluded,
        [
            json!([
                "alpha",
                "custom-build",
                "build-script-build",
                "cargo_build_dependency"
            ]),
            json!(["alpha", "test", "disabled", "test_and_bench_disabled"])
        ]
    );
}

fn workspace_profile_stderr_kind(stderr: &[u8]) -> &'static str {
    match std::str::from_utf8(stderr).map(str::trim) {
        Ok("") => "whitespace",
        Ok("Blocking waiting for file lock on build directory") => "cargo_build_lock",
        Ok("ordinary coverage fixture diagnostic") => "fixture_diagnostic",
        _ => "unknown",
    }
}

#[test]
fn workspace_profile_stderr_labels_match_only_fixed_complete_hints() {
    for (bytes, expected) in [
        (b" \t\r\n".as_slice(), "whitespace"),
        (
            b"    Blocking waiting for file lock on build directory\n",
            "cargo_build_lock",
        ),
        (
            b"ordinary coverage fixture diagnostic\n",
            "fixture_diagnostic",
        ),
        (b"ordinary coverage fixture diagnostic\nother", "unknown"),
        (b"unclassified", "unknown"),
        (b"\xff", "unknown"),
    ] {
        assert_eq!(workspace_profile_stderr_kind(bytes), expected);
    }
}

#[test]
fn native_coverage_applies_worker_and_thread_profiles_to_the_written_report() {
    let directory = tempfile::tempdir().unwrap();
    let repo = directory.path();
    two_packages::create(repo);
    for package in ["alpha", "beta"] {
        fs::write(
            repo.join(package).join("src/lib.rs"),
            r#"
#[test]
fn records_execution() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let threads = std::env::args().find(|arg| arg.starts_with("--test-threads=")).unwrap();
    std::fs::write(root.join("ran"), format!("{} {threads}", env!("CARGO_PKG_NAME"))).unwrap();
}
"#,
        )
        .unwrap();
    }

    for (profile, flags, workers, threads, timeout, env) in [
        ("serial", [].as_slice(), 1, 1, 600, ["1", "1", "600"]),
        ("minimum", [].as_slice(), 1, 1, 1, ["1", "1", "1"]),
        ("empty-env", [].as_slice(), 2, 1, 900, ["", "", ""]),
        (
            "parallel",
            [
                "--workers",
                "2",
                "--test-threads",
                "2",
                "--timeout-seconds",
                "900",
            ]
            .as_slice(),
            2,
            2,
            900,
            ["1", "1", "600"],
        ),
    ] {
        let report_path = repo.join("reports").join(profile).join("coverage.json");
        let output = isolated(&mut Command::new(CLI))
            .current_dir(repo)
            .env("CARGO_TARGET_DIR", repo.join("target"))
            .env("CARGO_NET_OFFLINE", "true")
            .env("WORKSPACE_TEST_WORKERS", env[0])
            .env("WORKSPACE_TEST_THREADS", env[1])
            .env("WORKSPACE_TEST_TIMEOUT_SECONDS", env[2])
            .args(["__workspace-package-tests", "--repo"])
            .arg(repo)
            .arg("--report")
            .arg(&report_path)
            .args(flags)
            .output()
            .unwrap();
        macro_rules! check {
            ($condition:expr, $label:literal) => {
                assert!(
                    $condition,
                    "COCKPIT_WORKSPACE_PROFILE_FAILURE:{}:{}",
                    profile, $label,
                );
            };
        }
        check!(output.status.code() == Some(0), "exit_status");
        check!(output.stdout.is_empty(), "stdout_empty");
        assert!(
            output.stderr.is_empty(),
            "COCKPIT_WORKSPACE_PROFILE_FAILURE:{profile}:stderr_empty:{}:{}",
            workspace_profile_stderr_kind(&output.stderr),
            output.stderr.len(),
        );

        let report = read_json(&report_path);
        check!(report["reportPath"] == json!(report_path), "report_path");
        check!(report["state"] == "passed", "report_state");
        check!(report["workers"] == workers, "workers");
        check!(report["testThreads"] == threads, "test_threads");
        check!(report["groupTimeoutSeconds"] == timeout, "group_timeout");
        check!(report["processesSpawned"] == 2, "spawned");
        check!(
            report["maxConcurrentProcesses"] == workers,
            "peak_concurrency"
        );
        check!(report["executed"] == json!(["alpha", "beta"]), "executed");
        for package in ["alpha", "beta"] {
            let marker = repo.join(package).join("ran");
            check!(
                fs::read_to_string(&marker).unwrap()
                    == format!("{package} --test-threads={threads}"),
                "thread_marker"
            );
            fs::remove_file(marker).unwrap();
        }
    }
}

#[test]
fn native_coverage_reports_invalid_timeout_profiles_before_package_execution() {
    let directory = tempfile::tempdir().unwrap();
    let repo = directory.path();
    two_packages::create(repo);
    for value in ["0", "901", "1.5", "invalid", "01", "+1"] {
        let report_path = repo.join("reports").join(format!("{value}.json"));
        let output = isolated(&mut Command::new(CLI))
            .current_dir(repo)
            .env("CARGO_TARGET_DIR", repo.join("target"))
            .env("WORKSPACE_TEST_WORKERS", "1")
            .env("WORKSPACE_TEST_THREADS", "1")
            .env("WORKSPACE_TEST_TIMEOUT_SECONDS", value)
            .args(["__workspace-package-tests", "--repo"])
            .arg(repo)
            .arg("--report")
            .arg(&report_path)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{value}: {output:?}");
        assert!(output.stdout.is_empty(), "{value}: {output:?}");
        let diagnostic = String::from_utf8(output.stderr).unwrap();
        assert!(
            diagnostic.contains("WORKSPACE_TEST_TIMEOUT_SECONDS must be an integer from 1 to 900"),
            "{value}: {diagnostic}"
        );
        let report = read_json(&report_path);
        assert_eq!(report["state"], "failed");
        assert_eq!(report["failurePhase"], "runner_setup");
        assert_eq!(report["planned"], json!([]));
        assert_eq!(report["executed"], json!([]));
        assert_eq!(report["groups"], json!([]));
        assert_eq!(report["failureDiagnosticTail"], diagnostic.trim_end());
        assert!(!repo.join("target").exists());
    }
}

#[test]
fn native_coverage_rejects_noncanonical_worker_and_thread_env_before_cargo() {
    let directory = tempfile::tempdir().unwrap();
    let repo = directory.path();
    two_packages::create(repo);

    for variable in ["WORKSPACE_TEST_WORKERS", "WORKSPACE_TEST_THREADS"] {
        for value in ["02", "+1", "0", " 1", "1 "] {
            let report_path = repo
                .join("reports")
                .join(format!("{variable}-{value}.json"));
            let output = isolated(&mut Command::new(CLI))
                .current_dir(repo)
                .env("CARGO_TARGET_DIR", repo.join("target"))
                .env("WORKSPACE_TEST_WORKERS", "1")
                .env("WORKSPACE_TEST_THREADS", "1")
                .env(variable, value)
                .args(["__workspace-package-tests", "--repo"])
                .arg(repo)
                .arg("--report")
                .arg(&report_path)
                .output()
                .unwrap();
            let context = format!("{variable}={value:?}: {output:?}");
            assert_eq!(output.status.code(), Some(1), "{context}");
            assert!(output.stdout.is_empty(), "{context}");
            let diagnostic = format!("{variable} must be a positive integer");
            assert_eq!(
                String::from_utf8(output.stderr).unwrap().trim_end(),
                diagnostic,
                "{context}"
            );
            let report = read_json(&report_path);
            assert_eq!(report["state"], "failed");
            assert_eq!(report["failurePhase"], "runner_setup");
            assert_eq!(report["failureDiagnosticTail"], diagnostic);
            for field in ["planned", "executed", "groups"] {
                assert_eq!(report[field], json!([]), "{field}: {context}");
            }
            assert!(!repo.join("target").exists(), "{context}");
        }
    }
}
