use super::{Lane, Result, required};
use anyhow::{Context, ensure};
use cockpit_cli::release_cargo_configuration::{
    audit_cargo_home, audit_committed_source, audit_invocation_paths,
};
use std::{
    env,
    path::{Path, PathBuf},
};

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

fn cargo(
    lane: &Lane,
    manifest: &Path,
    target: &str,
    programs: &[&str],
    packages: &[&str],
) -> Result<()> {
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
    cargo(lane, &source_manifest, target, &bins, &packages)?;
    tools.runtime = tools.binary("ai-cockpit");
    let artifact_manifest = lane.source.join("tests/ci/gate-plan-artifact/Cargo.toml");
    let native = if cfg!(target_os = "macos") {
        &[
            "cockpit-ci-build-warning-runner",
            "cockpit-macos-cargo-child-observer",
            "cockpit-macos-cargo-observation-plan",
            "cockpit-macos-rustdoc-population",
        ][..]
    } else if cfg!(windows) {
        &[
            "cockpit-windows-suite-aggregate",
            "cockpit-ci-build-warning-runner",
        ][..]
    } else if common {
        &["cockpit-hci-formal"][..]
    } else {
        &[]
    };
    if !native.is_empty() {
        cargo(lane, &artifact_manifest, target, native, &[])?;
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
