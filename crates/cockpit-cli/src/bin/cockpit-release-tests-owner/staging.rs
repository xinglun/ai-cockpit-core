use super::{Request, owned_capture_with_environment, source::require_outside};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{fs, path::Path, time::Instant};

pub(super) fn prepare(request: &Request, deadline: Instant) -> Result<()> {
    let stage = request.scratch.join("release-tests-owned-tool-stage");
    fs::create_dir(&stage).context("tool staging scratch must be new")?;
    let runtime_target = stage.join("runtime");
    let formal_target = stage.join("formal");
    let verifier_root = stage.join("proof");
    fs::create_dir(&verifier_root)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&verifier_root, fs::Permissions::from_mode(0o700))?;
    }
    let runtime = runtime_target.join("release/ai-cockpit");
    let formal = formal_target.join("release/cockpit-hci-formal");
    ensure!(
        request.runtime == runtime
            && request.formal == formal
            && request.verus_tool_root == verifier_root,
        "reviewed tool destinations do not match the fresh exact owner paths"
    );
    let run_build = |id: &str, target: &Path, mut argv: Vec<String>| -> Result<()> {
        argv.extend([
            "--target-dir".into(),
            target.to_str().context("target path not UTF-8")?.to_owned(),
        ]);
        let tool_path = request
            .cargo
            .parent()
            .context("reviewed Cargo missing compiler directory")?;
        let allow_path =
            std::env::join_paths([tool_path, Path::new("/usr/bin"), Path::new("/bin")])?;
        owned_capture_with_environment(
            request,
            &request.cargo,
            id,
            argv,
            vec![
                ("PATH".into(), allow_path),
                (
                    "CARGO_HOME".into(),
                    request.cargo_home.clone().into_os_string(),
                ),
                (
                    "RUSTUP_HOME".into(),
                    request.rustup_home.clone().into_os_string(),
                ),
                ("RUSTC".into(), request.rustc.clone().into_os_string()),
            ],
            deadline,
        )?;
        Ok(())
    };
    run_build(
        "release-tests-stage-candidate-runtime",
        &runtime_target,
        [
            "build",
            "--locked",
            "--offline",
            "--release",
            "--package",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
    )?;
    run_build(
        "release-tests-stage-formal-driver",
        &formal_target,
        [
            "build",
            "--locked",
            "--offline",
            "--release",
            "--manifest-path",
            "tests/ci/gate-plan-artifact/Cargo.toml",
            "--bin",
            "cockpit-hci-formal",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
    )?;
    for (tool, expected) in [
        (&runtime, &request.runtime_sha256),
        (&formal, &request.formal_sha256),
    ] {
        require_outside(tool, request, false)?;
        ensure!(
            cockpit_release::manifest::sha256_file(tool)? == *expected,
            "reviewed candidate Runtime or formal driver digest differs from the actual owned build"
        );
    }
    let provision_tools = stage.join("provision-tools");
    fs::create_dir(&provision_tools)?;
    let staged_rustup = provision_tools.join("rustup");
    fs::copy(&request.rustup, &staged_rustup)?;
    ensure!(
        cockpit_release::manifest::sha256_file(&staged_rustup)? == request.rustup_sha256,
        "reviewed Rustup changed before private verifier provisioning"
    );
    let allow_path = std::env::join_paths([
        provision_tools.as_path(),
        Path::new("/usr/bin"),
        Path::new("/bin"),
    ])?;
    let output = owned_capture_with_environment(
        request,
        &formal,
        "release-tests-stage-pinned-verifier",
        vec![
            "--stage-release-tests-proof-tools".into(),
            verifier_root
                .to_str()
                .context("proof root not UTF-8")?
                .into(),
            request.approved_expires_at.to_string(),
        ],
        vec![
            ("PATH".into(), allow_path),
            ("RUSTUP_AUTO_INSTALL".into(), "0".into()),
        ],
        deadline,
    )?;
    let observed: Value = serde_json::from_slice(&output)?;
    ensure!(
        observed["kind"] == "release_tests_prepared_proof_tools"
            && observed["providerVerified"] == false
            && observed["formalAcceptance"] == false,
        "reviewed formal staging did not return its owned proof tool observation"
    );
    require_outside(&request.verus, request, false)?;
    ensure!(
        request.verus.starts_with(&verifier_root)
            && cockpit_release::manifest::sha256_file(&request.verus)? == request.verus_sha256,
        "actual prepared verifier differs from the independently reviewed pin"
    );
    Ok(())
}
