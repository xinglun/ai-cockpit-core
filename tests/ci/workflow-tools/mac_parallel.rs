use super::*;

fn require_success(command: &mut Command) -> Result<()> {
    let code = status(command)?;
    if code != 0 {
        return Err(format!("Mac workflow-owned phase failed: {code}").into());
    }
    Ok(())
}

fn bind_args(command: &mut Command) -> Result<()> {
    for name in [
        "GITHUB_SHA",
        "GITHUB_WORKFLOW_SHA",
        "GITHUB_RUN_ID",
        "GITHUB_RUN_ATTEMPT",
    ] {
        command.arg(env::var(name)?);
    }
    Ok(())
}

fn plan(authority: bool) -> Result<i32> {
    let source = path("GITHUB_WORKSPACE")?;
    let temp = path("RUNNER_TEMP")?;
    let cargo = path("CI_MAC_CARGO")?;
    let authority_dir = temp.join("mac-authority");
    if authority {
        fs::create_dir(&authority_dir)?;
    }
    let host = native_host()?;
    let metadata = temp.join("mac-metadata.json");
    let output = fs::File::create_new(&metadata)?;
    require_success(
        Command::new(&cargo)
            .current_dir(&source)
            .args([
                "metadata",
                "--format-version",
                "1",
                "--locked",
                "--offline",
                "--filter-platform",
                host,
            ])
            .stdout(output),
    )?;
    let population = authority_dir.join("population.json");
    if authority {
        let mut command = Command::new(path("CI_MAC_POPULATION")?);
        command
            .current_dir(&source)
            .arg(&source)
            .arg(&metadata)
            .arg(&cargo)
            .arg(path("CI_MAC_WARNING_RUNNER")?);
        bind_args(&mut command)?;
        require_success(command.arg(&population))?;
    }
    let local = temp.join("mac-local-plan");
    fs::create_dir(&local)?;
    let mut command = Command::new(path("CI_MAC_PLAN")?);
    command
        .current_dir(&source)
        .arg(&source)
        .arg(&metadata)
        .arg(temp.join("mac-workspace-build.jsonl"))
        .arg(&population)
        .arg(&cargo);
    bind_args(&mut command)?;
    command.arg(&local);
    if !authority {
        command
            .arg(env::var("MAC_ROLE")?)
            .arg(path("CI_MAC_WARNING_RUNNER")?);
    }
    require_success(&mut command)?;
    if authority {
        fs::copy(
            local.join("inventory.json"),
            authority_dir.join("inventory.json"),
        )?;
        fs::copy(
            local.join("portable-capsule.json"),
            authority_dir.join("portable-capsule.json"),
        )?;
        fs::copy(
            local.join("scanner.json"),
            authority_dir.join("scanner.plan.json"),
        )?;
    }
    Ok(0)
}

fn native_host() -> Result<&'static str> {
    match env::consts::ARCH {
        "aarch64" => Ok("aarch64-apple-darwin"),
        "x86_64" => Ok("x86_64-apple-darwin"),
        _ => Err("unsupported Mac workspace architecture".into()),
    }
}

pub(super) fn fetch() -> Result<i32> {
    status(
        Command::new(path("CI_MAC_CARGO")?)
            .current_dir(path("GITHUB_WORKSPACE")?)
            .args(["fetch", "--locked", "--target", native_host()?]),
    )
}

pub(super) fn authority() -> Result<i32> {
    plan(true)
}
pub(super) fn worker() -> Result<i32> {
    plan(false)
}

pub(super) fn scanner() -> Result<i32> {
    let temp = path("RUNNER_TEMP")?;
    let scope = temp.join("mac-authority");
    status(
        Command::new(path("CI_MAC_WARNING_RUNNER")?)
            .current_dir(path("GITHUB_WORKSPACE")?)
            .arg("check-macos-scanner")
            .arg(temp.join("mac-workspace-build.jsonl"))
            .arg("--receipt")
            .arg(scope.join("inventory.json"))
            .arg(scope.join("scanner.plan.json"))
            .arg(scope.join("scanner.receipt.json")),
    )
}

pub(super) fn role() -> Result<i32> {
    let role = env::var("MAC_ROLE")?;
    let roles: &[&str] = match role.as_str() {
        "libraries-docs" => &["libraries", "rustdoc"],
        "harness-a" => &["harness-a"],
        "harness-b" => &["harness-b"],
        _ => return Err("unknown planned Mac lane role".into()),
    };
    let source = path("GITHUB_WORKSPACE")?;
    let temp = path("RUNNER_TEMP")?;
    let local = temp.join("mac-local-plan");
    let receipt = temp.join("mac-role-result");
    fs::create_dir(&receipt)?;
    for lane in roles {
        let original = local.join(format!("{lane}.json"));
        let result = receipt.join(format!("{lane}.receipt.json"));
        require_success(
            Command::new(path("CI_MAC_WARNING_RUNNER")?)
                .current_dir(&source)
                .arg("observe-macos-cargo-plan")
                .arg(&original)
                .arg(path("CI_MAC_CHILD_OBSERVER")?)
                .arg(lane)
                .arg(local.join("inventory.json"))
                .arg(&result),
        )?;
        fs::copy(original, receipt.join(format!("{lane}.plan.json")))?;
    }
    Ok(0)
}

pub(super) fn aggregate() -> Result<i32> {
    let temp = path("RUNNER_TEMP")?;
    let authority = temp.join("mac-authority");
    let receipts = temp.join("mac-observation-pairs");
    fs::create_dir(&receipts)?;
    for (directory, lanes) in [
        ("mac-authority", &["scanner"][..]),
        ("mac-role-libraries-docs", &["libraries", "rustdoc"][..]),
        ("mac-role-harness-a", &["harness-a"][..]),
        ("mac-role-harness-b", &["harness-b"][..]),
    ] {
        for lane in lanes {
            for suffix in ["plan", "receipt"] {
                let name = format!("{lane}.{suffix}.json");
                let input = temp.join(directory).join(&name);
                let stat = fs::symlink_metadata(&input)?;
                if !stat.is_file() || stat.len() > 1024 * 1024 {
                    return Err("invalid Mac transported observation file".into());
                }
                fs::copy(input, receipts.join(name))?;
            }
        }
    }
    status(
        Command::new(path("CI_MAC_WARNING_RUNNER")?)
            .current_dir(path("GITHUB_WORKSPACE")?)
            .arg("aggregate-macos-receipts")
            .arg(authority.join("inventory.json"))
            .arg(receipts),
    )
}

pub(super) fn prepare_cleanup() -> Result<i32> {
    let runner = path("CI_MAC_WARNING_RUNNER")?;
    require_success(Command::new(&runner).args([
        "check-command",
        "--",
        "cargo",
        "build",
        "--locked",
        "-p",
        "cockpit-cli",
        "--bin",
        "ai-cockpit",
    ]))?;
    status(Command::new(runner).args([
        "check-command",
        "--",
        "cargo",
        "test",
        "--locked",
        "-p",
        "cockpit-verification",
        "--lib",
        "--no-run",
    ]))
}
