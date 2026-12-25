use sha2::{Digest, Sha256};
use std::{env, fs, path::Path, process::Command};

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(repo)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
fn selector_binds_the_provider_pr_revisions_and_verified_runtime() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    fs::create_dir_all(repo.join("target")).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.name", "Route fixture"]);
    git(
        &repo,
        &["config", "user.email", "route-fixture@example.invalid"],
    );
    git(&repo, &["commit", "--allow-empty", "-qm", "base"]);
    let base = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["commit", "--allow-empty", "-qm", "head"]);
    let head = git(&repo, &["rev-parse", "HEAD"]);
    git(
        &repo,
        &["commit", "--allow-empty", "-qm", "tested revision"],
    );
    let tested_revision = git(&repo, &["rev-parse", "HEAD"]);
    let source = root.path().join("fixture_selector.rs");
    fs::write(&source, r##"fn main() {
        let args = std::env::args().skip(1).collect::<Vec<_>>();
        assert_eq!(args[0], "__resolve-work-item");
        assert_eq!(&args[3..7], ["--event", "pull_request", "--head", &std::env::var("EXPECTED_HEAD").unwrap()]);
        assert_eq!(&args[9..], ["--pr-head-ref", "work/fixture", "--pr-url", "https://example.invalid/pull/1"]);
        std::fs::write(&args[8], r#"{"selectionMethod":"ordinary_repository_route","workItemId":null,"baseRevision":null}"#).unwrap();
    }"##).unwrap();
    let runtime = root
        .path()
        .join(format!("selector{}", env::consts::EXE_SUFFIX));
    let built = Command::new("rustc")
        .arg(&source)
        .arg("-o")
        .arg(&runtime)
        .output()
        .unwrap();
    assert!(built.status.success(), "{built:?}");
    let digest = hex::encode(Sha256::digest(fs::read(&runtime).unwrap()));
    let output = root.path().join("github-output");
    fs::write(&output, b"").unwrap();
    let invoke = |digest: &str, candidate: &str| {
        Command::new(env!("CARGO_BIN_EXE_cockpit-ci-select-route"))
            .env("GITHUB_WORKSPACE", &repo)
            .env("EVENT_NAME", "pull_request")
            .env("GITHUB_SHA", candidate)
            .env("PR_HEAD_SHA", &head)
            .env("PR_BASE_SHA", &base)
            .env("PR_HEAD_REF", "work/fixture")
            .env("PR_URL", "https://example.invalid/pull/1")
            .env("EXPECTED_HEAD", &head)
            .env("ROUTE_SELECTOR", &runtime)
            .env("ROUTE_RUNTIME_SHA256", digest)
            .env("GITHUB_OUTPUT", &output)
            .output()
            .unwrap()
    };
    let rejected = invoke(&"0".repeat(64), &tested_revision);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("selector digest does not match"));
    assert!(!repo.join("target/quality-selection.json").exists());
    let wrong_checkout = invoke(&digest, &head);
    assert_eq!(wrong_checkout.status.code(), Some(1), "{wrong_checkout:?}");
    assert!(
        String::from_utf8_lossy(&wrong_checkout.stderr)
            .contains("candidate checkout does not match GITHUB_SHA")
    );
    assert!(!repo.join("target/quality-selection.json").exists());
    assert!(fs::read_to_string(&output).unwrap().is_empty());
    let accepted = invoke(&digest, &tested_revision);
    assert!(accepted.status.success(), "{accepted:?}");
    assert_eq!(
        fs::read_to_string(output).unwrap(),
        format!(
            "selection_method=ordinary_repository_route\nwork_item_id=\nbase_revision={base}\nhead_revision={head}\n"
        )
    );
}

#[test]
fn selector_build_requires_an_independent_checkout_at_the_expected_revision() {
    let root = tempfile::tempdir().unwrap();
    let workspace = root.path().join("workspace");
    let selector = workspace.join("target/route-selector-source");
    fs::create_dir_all(selector.join("src")).unwrap();
    let initialize = |repo: &Path| {
        git(repo, &["init", "-q"]);
        git(repo, &["config", "user.name", "Route fixture"]);
        git(
            repo,
            &["config", "user.email", "route-fixture@example.invalid"],
        );
    };
    let workflow = workspace.join("target/route-controller-source");
    fs::create_dir(&workflow).unwrap();
    initialize(&workflow);
    git(
        &workflow,
        &["commit", "--allow-empty", "-qm", "workflow source"],
    );
    let workflow_revision = git(&workflow, &["rev-parse", "HEAD"]);
    let tools = root
        .path()
        .canonicalize()
        .unwrap()
        .join("ci-route-tools/debug");
    fs::create_dir_all(&tools).unwrap();
    let controller = tools.join(format!(
        "cockpit-ci-select-route{}",
        env::consts::EXE_SUFFIX
    ));
    fs::copy(env!("CARGO_BIN_EXE_cockpit-ci-select-route"), &controller).unwrap();
    initialize(&workspace);
    git(&workspace, &["commit", "--allow-empty", "-qm", "candidate"]);
    let candidate = git(&workspace, &["rev-parse", "HEAD"]);
    fs::write(
        selector.join("Cargo.toml"),
        "[package]\nname = \"cockpit-cli\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[[bin]]\nname = \"ai-cockpit\"\npath = \"src/main.rs\"\n",
    )
    .unwrap();
    fs::write(
        selector.join("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = \"cockpit-cli\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(
        selector.join("src/main.rs"),
        r#"fn main() {
            assert_eq!(std::env::args().skip(1).collect::<Vec<_>>(), ["__resolve-work-item", "--help"]);
        }"#,
    )
    .unwrap();
    let result_file = root.path().join("github-output");
    fs::write(&result_file, b"").unwrap();
    let invoke = |expected: &str, workflow_sha: &str, compiled: &str| {
        Command::new(&controller)
            .arg("build-selector")
            .env("GITHUB_WORKSPACE", &workspace)
            .env("EXPECTED_SELECTOR_SHA", expected)
            .env("GITHUB_WORKFLOW_SHA", workflow_sha)
            .env("WORKFLOW_CONTROLLER_COMPILED", compiled)
            .env("GITHUB_OUTPUT", &result_file)
            .env("RUNNER_TEMP", root.path())
            .output()
            .unwrap()
    };
    let rejected = invoke(&candidate, &workflow_revision, "success");
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr)
            .contains("trusted selector source revision mismatch")
    );
    assert!(fs::read_to_string(&result_file).unwrap().is_empty());

    initialize(&selector);
    git(&selector, &["add", "."]);
    git(&selector, &["commit", "-qm", "trusted selector"]);
    let expected = git(&selector, &["rev-parse", "HEAD"]);
    assert_ne!(candidate, expected);
    let wrong_workflow = invoke(&expected, &candidate, "success");
    assert_eq!(wrong_workflow.status.code(), Some(1), "{wrong_workflow:?}");
    assert!(
        String::from_utf8_lossy(&wrong_workflow.stderr)
            .contains("workflow controller source revision mismatch")
    );
    let skipped = invoke(&expected, &workflow_revision, "skipped");
    assert_eq!(skipped.status.code(), Some(1), "{skipped:?}");
    assert!(
        String::from_utf8_lossy(&skipped.stderr)
            .contains("workflow controller build was not verified")
    );
    assert!(fs::read_to_string(&result_file).unwrap().is_empty());
    let accepted = invoke(&expected, &workflow_revision, "success");
    assert!(accepted.status.success(), "{accepted:?}");
    let facts = fs::read_to_string(result_file).unwrap();
    let binary = facts
        .lines()
        .find_map(|line| line.strip_prefix("binary="))
        .unwrap();
    let digest = hex::encode(Sha256::digest(fs::read(binary).unwrap()));
    assert!(facts.lines().any(|line| line == format!("sha256={digest}")));
}

#[test]
fn route_build_rejects_incomplete_bindings_before_launch() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.name", "Route fixture"]);
    git(
        &repo,
        &["config", "user.email", "route-fixture@example.invalid"],
    );
    git(&repo, &["commit", "--allow-empty", "-qm", "candidate"]);
    let revision = git(&repo, &["rev-parse", "HEAD"]);
    let build = root
        .path()
        .canonicalize()
        .unwrap()
        .join("ci-route-tools/debug");
    fs::create_dir_all(&build).unwrap();
    let controller = build.join(format!(
        "cockpit-ci-select-route{}",
        env::consts::EXE_SUFFIX
    ));
    fs::copy(env!("CARGO_BIN_EXE_cockpit-ci-select-route"), &controller).unwrap();
    let warning = build.join(format!(
        "cockpit-ci-build-warning-runner{}",
        env::consts::EXE_SUFFIX
    ));
    let probe = root.path().join("warning-started");
    let source = root.path().join("warning_probe.rs");
    fs::write(
        &source,
        r#"fn main() {
        assert_eq!(std::env::args().nth(1).as_deref(), Some("route"));
        use std::io::Write;
        std::fs::OpenOptions::new().write(true).create_new(true).open(std::env::var_os("WARNING_PROBE").unwrap()).unwrap().write_all(b"once").unwrap();
        std::process::exit(23);
    }"#,
    )
    .unwrap();
    assert!(
        Command::new("rustc")
            .arg(&source)
            .arg("-o")
            .arg(&warning)
            .status()
            .unwrap()
            .success()
    );
    let output = root.path().join("github-output");
    fs::write(&output, b"").unwrap();
    let invoke = |provided: &Path, requested: &str, has_output: bool| {
        let mut command = Command::new(&controller);
        command
            .arg("build-runtime")
            .env("GITHUB_WORKSPACE", &repo)
            .env("RUNNER_TEMP", root.path())
            .env("ROUTE_SELECTOR_CONTROL", provided)
            .env("GITHUB_SHA", requested)
            .env("WARNING_PROBE", &probe)
            .env_remove("GITHUB_OUTPUT");
        if has_output {
            command.env("GITHUB_OUTPUT", &output);
        }
        command.output().unwrap()
    };
    for (provided, requested, has_output, diagnosis) in [
        (
            probe.as_path(),
            revision.as_str(),
            true,
            "route controller path does not match",
        ),
        (
            controller.as_path(),
            revision.as_str(),
            false,
            "GITHUB_OUTPUT missing",
        ),
        (
            controller.as_path(),
            "0000000000000000000000000000000000000000",
            true,
            "candidate checkout does not match GITHUB_SHA",
        ),
    ] {
        let rejected = invoke(provided, requested, has_output);
        assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
        let stderr = String::from_utf8_lossy(&rejected.stderr);
        assert!(
            stderr.contains(diagnosis),
            "expected {diagnosis:?}: {stderr}"
        );
        assert!(!probe.exists());
        assert_eq!(fs::metadata(&output).unwrap().len(), 0);
    }
    let accepted = invoke(&controller, &revision, true);
    assert_eq!(accepted.status.code(), Some(23), "{accepted:?}");
    assert_eq!(fs::read(probe).unwrap(), b"once");
}

#[test]
fn quiet_route_keeps_candidate_argv_diagnostics_and_status() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().canonicalize().unwrap();
    let trusted_tools = root.join("ci-route-tools/debug");
    fs::create_dir_all(&trusted_tools).unwrap();
    let controller = trusted_tools.join(format!(
        "cockpit-ci-select-route{}",
        env::consts::EXE_SUFFIX
    ));
    fs::copy(env!("CARGO_BIN_EXE_cockpit-ci-select-route"), &controller).unwrap();

    let workspace = root.join("selected workspace");
    let release = workspace.join("target/release");
    fs::create_dir_all(&release).unwrap();
    let source = root.join("candidate.rs");
    fs::write(
        &source,
        r#"fn main() {
            assert_eq!(std::env::args().skip(1).collect::<Vec<_>>(), ["__ci-quality-route"]);
            assert_eq!(std::env::current_dir().unwrap(), std::path::PathBuf::from(std::env::var_os("GITHUB_WORKSPACE").unwrap()));
            println!("hidden route JSON");
            eprintln!("visible route diagnostic");
            std::process::exit(23);
        }"#,
    )
    .unwrap();
    let build = Command::new("rustc")
        .arg(source)
        .arg("-o")
        .arg(release.join("ai-cockpit"))
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");

    let result = Command::new(controller)
        .arg("execute-route")
        .env("RUNNER_TEMP", &root)
        .env("GITHUB_WORKSPACE", &workspace)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(23), "{result:?}");
    assert!(result.stdout.is_empty(), "{result:?}");
    assert_eq!(result.stderr, b"visible route diagnostic\n");
}
