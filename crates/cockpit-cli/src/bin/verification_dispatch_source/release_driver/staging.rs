use super::{Lane, Result, required};
use anyhow::{Context, ensure};
use cockpit_cli::release_cargo_configuration::{
    audit_cargo_home, audit_committed_source, audit_invocation_paths,
};
use cockpit_release::release_native_test_lane::NativeReleaseTestLane;
use cockpit_verification::gate_plan::{
    GateDefinition, GatePlanInput, load_manifest, plan_gate_route,
    registered_full_release_native_gates,
};
use std::{
    env,
    path::{Path, PathBuf},
};

const ARTIFACT_MANIFEST: &str = "tests/ci/gate-plan-artifact/Cargo.toml";
const ARTIFACT_LOCK: &str = "tests/ci/gate-plan-artifact/Cargo.lock";

pub(super) struct Tools {
    pub(super) runtime: PathBuf,
    pub(super) stage: PathBuf,
    pub(super) suite: Vec<PathBuf>,
}
impl Tools {
    pub(super) fn pins(&self, target: &str) -> Result<Vec<String>> {
        let mut files = vec![self.runtime.clone()];
        files.extend(self.suite.iter().cloned());
        if target == "x86_64-unknown-linux-gnu" {
            files.extend(
                [
                    "cockpit-runtime-shadow-policy",
                    "cockpit-release-tests-owner",
                    "cockpit-hci-formal",
                ]
                .map(|name| self.binary(name)),
            );
        }
        files.iter().map(|path| Lane::digest(path)).collect()
    }

    pub(super) fn binary(&self, name: &str) -> PathBuf {
        self.stage
            .join(format!("{name}{}", env::consts::EXE_SUFFIX))
    }
}

fn audit(lane: &Lane, manifest: &Path) -> Result<()> {
    let path = manifest
        .strip_prefix(&lane.source)
        .context("Cargo manifest is outside the exact Release test source")?;
    audit_committed_source(&lane.source, required(&lane.scope, "head")?, |args| {
        crate::git(&lane.source, args)
            .map(String::into_bytes)
            .map_err(anyhow::Error::msg)
    })?;
    audit_cargo_home(&lane.source, &lane.path("cargo-home"))?;
    audit_invocation_paths(&lane.source, lane.scratch.path(), &[path])?;
    Ok(())
}

fn fetch(lane: &Lane, manifest: &Path, target: &str) -> Result<()> {
    audit(lane, manifest)?;
    let mut fetch = lane.command(&lane.cargo, &lane.source)?;
    fetch
        .env_remove("CARGO_NET_OFFLINE")
        .env("RUSTDOC", &lane.rustdoc)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .args(["fetch", "--locked", "--target", target, "--manifest-path"])
        .arg(manifest);
    lane.capture(fetch, "fetch exact locked Release test dependencies")?;
    audit(lane, manifest)?;
    Ok(())
}

fn build(lane: &Lane, manifest: &Path, programs: &[&str], packages: &[&str]) -> Result<()> {
    let mut build = lane.command(&lane.cargo, &lane.source)?;
    build
        .env("RUSTDOC", &lane.rustdoc)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .args([
            "build",
            "--locked",
            "--offline",
            "--release",
            "--manifest-path",
        ])
        .arg(manifest)
        .arg("--target-dir")
        .arg(lane.path("build"));
    for package in packages {
        build.args(["--package", package]);
    }
    for program in programs {
        build.args(["--bin", program]);
    }
    lane.capture(build, "build exact Release test executables")?;
    audit(lane, manifest)?;
    Ok(())
}

fn uses_artifact_workspace(gate: &GateDefinition) -> bool {
    let cargo = gate
        .command
        .iter()
        .map(String::as_str)
        .take_while(|value| *value != "--");
    cargo.clone().take(2).eq(["cargo", "test"])
        && (cargo
            .clone()
            .zip(cargo.clone().skip(1))
            .any(|(flag, value)| flag == "--manifest-path" && value == ARTIFACT_MANIFEST)
            || cargo
                .clone()
                .any(|value| value.strip_prefix("--manifest-path=") == Some(ARTIFACT_MANIFEST)))
}

fn requires_registered_artifact_workspace(lane: &Lane, target: &str) -> Result<bool> {
    let native =
        NativeReleaseTestLane::parse(target).context("unregistered Release native lane")?;
    let head = required(&lane.scope, "head")?;
    let (committed, digest) = super::super::read_committed_manifest(&lane.git, &lane.source, head)
        .map_err(anyhow::Error::msg)?;
    ensure!(
        digest.as_str() == required(&lane.scope, "manifestDigest")?,
        "Release native staging manifest differs from admitted C"
    );
    let manifest = load_manifest(committed.bytes())?;
    let plan = plan_gate_route(
        &manifest,
        &GatePlanInput {
            base_revision: required(&lane.scope, "base")?.into(),
            head_revision: head.into(),
            stage: "release".into(),
            risk: "high".into(),
            manifest_digest: digest.to_string(),
            ..GatePlanInput::default()
        },
    )?;
    Ok(
        registered_full_release_native_gates(&manifest, &plan, native.os())?
            .into_iter()
            .any(uses_artifact_workspace),
    )
}

fn verify_artifact_inputs(lane: &Lane) -> Result<()> {
    let head = required(&lane.scope, "head")?;
    for relative in [ARTIFACT_MANIFEST, ARTIFACT_LOCK] {
        let committed = crate::git(
            &lane.source,
            &["cat-file", "blob", &format!("{head}:{relative}")],
        )
        .map_err(anyhow::Error::msg)?;
        super::super::release::recorded_file(&lane.source, relative, committed.as_bytes())
            .map_err(anyhow::Error::msg)?;
    }
    Ok(())
}

fn artifact_tool_programs(native: NativeReleaseTestLane) -> &'static [&'static str] {
    if native.os() == "macos" {
        &[
            "cockpit-ci-build-warning-runner",
            "cockpit-macos-cargo-child-observer",
            "cockpit-macos-cargo-observation-plan",
            "cockpit-macos-rustdoc-population",
        ][..]
    } else if native.os() == "windows" {
        &[
            "cockpit-windows-suite-aggregate",
            "cockpit-ci-build-warning-runner",
        ][..]
    } else if native.target() == "x86_64-unknown-linux-gnu" {
        &["cockpit-hci-formal"][..]
    } else {
        &[]
    }
}

pub(super) fn prepare(lane: &Lane, target: &str) -> Result<Tools> {
    let stage = lane.path("build").join("release");
    let mut tools = Tools {
        runtime: PathBuf::new(),
        stage,
        suite: Vec::new(),
    };
    let source_manifest = lane.source.join("Cargo.toml");
    ensure!(
        source_manifest.is_file(),
        "C has no Rust workspace manifest"
    );
    let common = target == "x86_64-unknown-linux-gnu";
    let mut bins = vec!["ai-cockpit"];
    let mut packages = vec!["cockpit-cli"];
    if common {
        packages.push("cockpit-verification");
        bins.extend([
            "cockpit-release-tests-owner",
            "cockpit-runtime-shadow-policy",
        ]);
    }
    let native = artifact_tool_programs(
        NativeReleaseTestLane::parse(target).context("unregistered Release native lane")?,
    );
    let registered_artifact_workspace = requires_registered_artifact_workspace(lane, target)?;
    fetch(lane, &source_manifest, target)?;
    build(lane, &source_manifest, &bins, &packages)?;
    tools.runtime = tools.binary("ai-cockpit");
    let artifact_manifest = lane.source.join(ARTIFACT_MANIFEST);
    if !native.is_empty() || registered_artifact_workspace {
        verify_artifact_inputs(lane)?;
        fetch(lane, &artifact_manifest, target)?;
        if !native.is_empty() {
            build(lane, &artifact_manifest, native, &[])?;
        }
        verify_artifact_inputs(lane)?;
    }
    if cfg!(target_os = "macos") {
        let runner = tools.binary("ci-workflow-tools");
        let mut rust = lane.command(&lane.rustc, &lane.source)?;
        rust.args(["--edition=2024", "-D", "warnings"])
            .arg(lane.source.join("tests/ci/workflow-tools.rs"))
            .arg("-o")
            .arg(&runner);
        lane.capture(rust, "build exact Mac native suite controller")?;
        tools.suite.push(runner);
    }
    if !cfg!(target_os = "linux") {
        tools.suite.extend(
            native
                .iter()
                .map(|name| tools.binary(name))
                .collect::<Vec<_>>(),
        );
    }
    Lane::digest(&tools.runtime).context("cannot read built Runtime identity")?;
    Ok(tools)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST;
    use serde_json::Value;
    use std::fs;

    #[test]
    fn release_suite_rejects_unsorted_manifest_before_cargo() {
        let target = "x86_64-unknown-linux-gnu";
        assert!(!artifact_tool_programs(NativeReleaseTestLane::parse(target).unwrap()).is_empty());
        let repo = tempfile::tempdir().unwrap();
        let source = repo.path().canonicalize().unwrap();
        let git = crate::executable("git").unwrap().canonicalize().unwrap();
        let invoke = |args: &[&str]| {
            let output = std::process::Command::new(&git)
                .current_dir(&source)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env(
                    "GIT_CONFIG_GLOBAL",
                    if cfg!(windows) { "NUL" } else { "/dev/null" },
                )
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{args:?}: {:?}", output.stderr);
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        invoke(&["init", "-q"]);
        fs::write(source.join("Cargo.toml"), "[workspace]\n").unwrap();
        let path = cockpit_verification::committed_gate_manifest::REGISTERED_GATE_PATH;
        fs::create_dir_all(source.join(path).parent().unwrap()).unwrap();
        let mut wire: Value = serde_json::from_slice(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let tests = wire["prePushRegressions"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find_map(|regression| {
                regression["exactTests"]
                    .as_array_mut()
                    .filter(|tests| tests.len() > 1)
            })
            .unwrap();
        tests.swap(0, 1);
        let invalid = serde_json::to_vec(&wire).unwrap();
        assert!(load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).is_ok());
        fs::write(source.join(path), &invalid).unwrap();
        invoke(&["add", "."]);
        invoke(&["commit", "-qm", "synthetic unsorted manifest"]);
        let head = invoke(&["rev-parse", "HEAD"]);
        let scratch = tempfile::tempdir().unwrap();
        let missing = scratch.path().join("no-cargo");
        let lane = Lane {
            scope: serde_json::json!({
                "head": head,
                "manifestDigest": cockpit_core::Digest::sha256_bytes(&invalid).to_string(),
            }),
            source: source.clone(),
            controller: source,
            git,
            cargo: missing.clone(),
            rustc: missing.clone(),
            rustdoc: missing.clone(),
            rustup: missing,
            scratch,
            expires: u64::MAX,
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(30),
        };
        let Err(error) = prepare(&lane, target) else {
            panic!("unsorted manifest unexpectedly admitted");
        };
        assert!(
            error
                .to_string()
                .contains("invalid pre-push regression registration"),
            "{error:#}"
        );
    }

    #[test]
    fn registered_arm_native_tests_need_independent_dependencies_without_extra_tool_builds() {
        let mut manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let input = GatePlanInput {
            base_revision: "1".repeat(40),
            head_revision: "2".repeat(40),
            stage: "release".into(),
            risk: "high".into(),
            manifest_digest: cockpit_core::Digest::sha256_bytes(
                REGISTERED_REPOSITORY_GATE_MANIFEST,
            )
            .to_string(),
            ..GatePlanInput::default()
        };
        let arm = NativeReleaseTestLane::parse("aarch64-unknown-linux-gnu").unwrap();
        assert!(artifact_tool_programs(arm).is_empty());
        assert_eq!(
            artifact_tool_programs(
                NativeReleaseTestLane::parse("x86_64-unknown-linux-gnu").unwrap()
            ),
            ["cockpit-hci-formal"]
        );
        let inspect = |manifest: &cockpit_verification::gate_plan::GateManifest| {
            registered_full_release_native_gates(
                manifest,
                &plan_gate_route(manifest, &input).unwrap(),
                arm.os(),
            )
            .unwrap()
            .into_iter()
            .any(uses_artifact_workspace)
        };
        assert!(inspect(&manifest));
        for gate in &mut manifest.gates {
            if uses_artifact_workspace(gate) {
                gate.native_evidence
                    .retain(|need| need.platform.as_os() != arm.os());
            }
        }
        assert!(!inspect(&manifest));
    }
}
