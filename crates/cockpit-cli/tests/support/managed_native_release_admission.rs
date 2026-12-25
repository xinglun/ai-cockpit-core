use super::*;

pub(super) fn run_managed_native_release_admission() {
    use cockpit_core::Digest;
    use cockpit_protocol::{ReleasePlan, ReleasePlanEnvelope};

    let fixture = Fixture::new();
    let root = &fixture.repository;
    let manifest = fixture.repository_manifest(
        "repository_gate_manifest.json",
        json!([{"category":"fixture","id":"fixture_git","minimumProfile":"light","command":["git","--version"]}]),
    );
    let git = |args: &[&str]| {
        String::from_utf8(checked(Command::new("git").current_dir(root).args(args)).stdout)
            .unwrap()
            .trim()
            .to_owned()
    };
    let command = |operation: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        command.args([operation, "--repo"]).arg(root);
        command
    };
    checked(&mut command("attach"));
    git(&["add", "-A"]);
    git(&["commit", "-qm", "bind attached fixture"]);
    let base = git(&["rev-parse", "HEAD"]);
    checked(command("start").args([
        "--deliverable",
        "repository_work",
        "--id",
        "WI-CI-FIX",
        "--intent",
        "check managed release admission",
        "--goal",
        "validate exact Contract and source identity",
        "--scope",
        "docs/**",
        "--out-of-scope",
        "target/**",
        "--authority",
        "authorized",
        "--acceptance",
        "authorize a single benign fixture gate",
    ]));
    git(&["add", "-A"]);
    git(&["commit", "-qm", "bind managed fixture Contract"]);
    let head = git(&["rev-parse", "HEAD"]);
    let tree = git(&["rev-parse", "HEAD^{tree}"]);
    let contract = root.join(CONTRACT);
    let target = root.join("target");
    fs::create_dir_all(&target).unwrap();
    let route = target.join("release-quality-route.json");
    checked(
        command("gate-plan")
            .arg("--manifest")
            .arg(&manifest)
            .args([
                "--base", &base, "--head", &head, "--stage", "release", "--risk", "high",
            ])
            .arg("--contract")
            .arg(&contract)
            .arg("--receipt")
            .arg(&route),
    );
    let report = target.join("rust-contract-quality-gate.json");
    checked(
        command("gate")
            .arg("--contract")
            .arg(&contract)
            .args([
                "--stage",
                "release",
                "--runner",
                "hosted",
                "--base-revision",
                &base,
            ])
            .arg("--report")
            .arg(&report),
    );
    let report_bytes = fs::read(&report).unwrap();
    let report_json = read_json(&report);
    let plan = ReleasePlanEnvelope::new(ReleasePlan::resolve_input(serde_json::from_value(json!({
        "schemaVersion":1,"repositoryId": report_json["repositoryId"],
        "event":"workflow_dispatch","headRevision":head,"sourceRevision":head,"baseRevision":base,
        "workItemId":"WI-CI-FIX","contractPath":CONTRACT,"contractDigest":Digest::sha256_bytes(&fs::read(&contract).unwrap()),
        "version":"1.2.3","toTag":"v1.2.3","publishCandidate":true
    })).unwrap()).unwrap()).unwrap();
    write_json(
        &target.join("release-input-preflight.json"),
        &serde_json::to_value(&plan).unwrap(),
    );
    let triple = match (env::consts::OS, env::consts::ARCH) {
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("windows", "x86_64") => "x86_64-pc-windows-msvc",
        _ => panic!("unsupported test host"),
    };
    let native = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        command
            .args(["__repository-gate-execute", "--release-session", "--repo"])
            .arg(root)
            .env("GITHUB_ACTIONS", "true")
            .env("GITHUB_EVENT_NAME", "workflow_dispatch")
            .env("GITHUB_SHA", &head)
            .env("GITHUB_WORKFLOW_SHA", &head)
            .env("GITHUB_REPOSITORY_ID", "42")
            .env("GITHUB_RUN_ID", "101")
            .env("GITHUB_RUN_ATTEMPT", "1")
            .env("AI_COCKPIT_RELEASE_NATIVE_TARGET", triple)
            .env("AI_COCKPIT_RELEASE_SOURCE_TREE", &tree)
            .env(
                "AI_COCKPIT_GOVERNANCE_RELEASE_PLAN_DIGEST",
                plan.plan_digest.as_str(),
            );
        command
    };
    let ledger = target.join("release-native-gates.json");
    for (key, value) in [
        ("AI_COCKPIT_RELEASE_SOURCE_TREE", "wrong"),
        ("AI_COCKPIT_RELEASE_NATIVE_TARGET", "wrong"),
        ("AI_COCKPIT_GOVERNANCE_RELEASE_PLAN_DIGEST", "wrong"),
    ] {
        let output = run(native().env(key, value));
        assert!(!output.status.success(), "{key}: {output:?}");
        assert!(!ledger.exists(), "{key} reached execution");
    }
    let mut wrong = report_json.clone();
    wrong["workItemId"] = json!("WI-other");
    write_json(&report, &wrong);
    let rejected = run(&mut native());
    assert!(!rejected.status.success(), "{rejected:?}");
    assert!(!ledger.exists());
    fs::write(&report, &report_bytes).unwrap();
    let accepted = run(&mut native());
    assert!(accepted.status.success(), "{accepted:?}");
    let evidence = read_json(&ledger);
    assert_eq!(evidence["state"], "host_complete");
    assert_eq!(
        evidence["identity"]["contractGateReportDigest"],
        Digest::sha256_bytes(&report_bytes).to_string()
    );
    assert_eq!(evidence["identity"]["providerRepositoryId"], 42);
    assert_eq!(evidence["identity"]["sourceTree"], tree);
    assert_eq!(evidence["gates"][0]["id"], "fixture_git");
    assert_eq!(evidence["gates"][0]["state"], "passed");
}
