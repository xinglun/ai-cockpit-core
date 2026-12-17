#[cfg(test)]
use super::is_canonical_native_clippy;
#[cfg(target_os = "linux")]
use super::run_linux_owned_workspace;
use super::{NativeTestScratch, run_local_registered_cargo_gate, select_registered_native_cargo};
use anyhow::{Context, Result, anyhow, ensure};
use cockpit_core::Digest;
use cockpit_release::release_native_test_lane::NativeReleaseTestLane;
use cockpit_verification::gate_plan::{
    GatePlanInput, load_manifest, plan_gate_route, registered_full_release_native_gates,
};
use std::{
    ffi::OsString,
    time::{Duration, Instant},
};

#[path = "native_ledger.rs"]
mod native_ledger;
#[path = "platform_suite.rs"]
mod platform_suite;
#[cfg(all(windows, test))]
pub(super) use platform_suite::assert_catalog_scope;
#[cfg(test)]
pub(super) use platform_suite::assert_mac_phase_diagnostics_require_bound_direct_failure_status;
#[cfg(windows)]
#[path = "windows_drive_path.rs"]
mod windows_drive_path;

#[derive(Clone, clap::Parser)]
struct LocalNativeRequest {
    #[arg(long)]
    repo: std::path::PathBuf,
    #[arg(long)]
    base: String,
    #[arg(long)]
    head: String,
    #[arg(long)]
    tree: String,
    #[arg(long)]
    target: String,
    #[arg(long)]
    manifest_digest: String,
    #[arg(long)]
    lock_digest: String,
    #[arg(long)]
    git: std::path::PathBuf,
    #[arg(long)]
    git_sha256: String,
    #[arg(long)]
    cargo: std::path::PathBuf,
    #[arg(long)]
    cargo_sha256: String,
    #[arg(long)]
    rustc_sha256: String,
    #[arg(long)]
    cargo_home: std::path::PathBuf,
    #[arg(long)]
    scratch: std::path::PathBuf,
    #[arg(long)]
    gate: Option<String>,
    #[arg(long, conflicts_with = "gate")]
    native_suite: bool,
    #[cfg(windows)]
    #[arg(long, requires = "native_all")]
    windows_target_catalog: bool,
    #[arg(long, conflicts_with_all = ["gate", "native_suite"])]
    native_index: bool,
    #[arg(long, conflicts_with_all = ["gate", "native_suite", "native_index"])]
    native_all: bool,
    #[arg(long, requires = "native_all")]
    native_owner_deadline_unix: Option<u64>,
    #[arg(long)]
    suite_tool_dir: Option<std::path::PathBuf>,
    #[arg(long)]
    suite_tool_digests: Option<String>,
    #[arg(long)]
    suite_budget_seconds: Option<u64>,
    #[arg(long)]
    windows_workflow: Option<std::path::PathBuf>,
    #[arg(long)]
    windows_workflow_digest: Option<String>,
    #[cfg(target_os = "linux")]
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..=2700))]
    workspace_suite_seconds: Option<u64>,
}

#[cfg(windows)]
fn admit_paths(mut request: LocalNativeRequest) -> Result<LocalNativeRequest> {
    for path in [
        &mut request.repo,
        &mut request.git,
        &mut request.cargo,
        &mut request.cargo_home,
        &mut request.scratch,
    ] {
        *path = windows_drive_path::canonical_exact(path)?;
    }
    for path in [
        request.suite_tool_dir.as_mut(),
        request.windows_workflow.as_mut(),
    ]
    .into_iter()
    .flatten()
    {
        *path = windows_drive_path::canonical_exact(path)?;
    }
    Ok(request)
}

fn capture_native_inputs(
    request: &LocalNativeRequest,
    deadline: std::time::Instant,
) -> Result<(Vec<u8>, String, Option<Digest>)> {
    capture_native_inputs_inner(
        request,
        deadline,
        #[cfg(windows)]
        false,
    )
}

fn capture_native_inputs_inner(
    request: &LocalNativeRequest,
    deadline: std::time::Instant,
    #[cfg(windows)] catalog_job: bool,
) -> Result<(Vec<u8>, String, Option<Digest>)> {
    use cockpit_verification::committed_gate_manifest::{
        CommittedGateManifestEntry, REGISTERED_GATE_PATH,
    };
    let probe = |args: &[&str], bytes: usize| {
        let mut command = std::process::Command::new(&request.git);
        command
            .env_clear()
            .current_dir(&request.repo)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .args([
                "--no-replace-objects",
                "--literal-pathspecs",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.untrackedCache=false",
            ])
            .args(args);
        #[cfg(windows)]
        if let Some(system) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", system);
        }
        #[cfg(windows)]
        if catalog_job {
            return platform_suite::windows_catalog_output(command, deadline, bytes, 1024);
        }
        cockpit_agent::run_bounded_probe_until(command, deadline, bytes, 1024)
            .map_err(anyhow::Error::from)
    };
    let observed = |args: &[&str], bytes| -> Result<Vec<u8>> {
        let output = probe(args, bytes)?;
        ensure!(
            output.status.success() && output.stderr.is_empty(),
            "pinned native Git observation refused"
        );
        Ok(output.stdout)
    };
    let detached = probe(&["symbolic-ref", "--quiet", "HEAD"], 256)?;
    ensure!(
        detached.status.code() == Some(1)
            && detached.stdout.is_empty()
            && detached.stderr.is_empty(),
        "native tests require detached candidate HEAD"
    );
    let root = observed(&["rev-parse", "--show-toplevel"], 32768)?;
    let head = observed(&["rev-parse", "--verify", "HEAD^{commit}"], 128)?;
    let tree = observed(&["rev-parse", "--verify", "HEAD^{tree}"], 128)?;
    ensure!(
        std::path::Path::new(std::str::from_utf8(&root)?.trim_end()).canonicalize()?
            == request.repo
            && std::str::from_utf8(&head)?.trim_end() == request.head
            && std::str::from_utf8(&tree)?.trim_end() == request.tree
            && request.base.len() == 40
            && request
                .base
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && request.base.bytes().any(|b| b != b'0')
            && observed(
                &["merge-base", "--is-ancestor", &request.base, &request.head],
                128
            )?
            .is_empty()
            && observed(
                &{
                    let args = [
                        "status",
                        "--porcelain=v1",
                        "-z",
                        "--untracked-files=all",
                        "--ignored=matching",
                    ];
                    #[cfg(windows)]
                    let strict = catalog_job;
                    #[cfg(not(windows))]
                    let strict = false;
                    args[..if strict { 5 } else { 4 }].to_vec()
                },
                65536
            )?
            .is_empty(),
        "native tests require the exact clean checkout and its bound ancestor"
    );
    let config = crate::native_gate_execution::cargo_configuration::audit_committed_source(
        &request.repo,
        &request.head,
        |args| observed(args, 4096),
    )?;
    crate::native_gate_execution::cargo_configuration::audit_cargo_home(
        &request.repo,
        &request.cargo_home,
    )?;
    let listing = probe(
        &[
            "--no-replace-objects",
            "--literal-pathspecs",
            "ls-tree",
            "-lz",
            &request.head,
            "--",
            REGISTERED_GATE_PATH,
        ],
        256,
    )?;
    ensure!(
        listing.status.success() && listing.stderr.is_empty(),
        "manifest tree entry unavailable"
    );
    let entry = CommittedGateManifestEntry::parse_ls_tree(std::str::from_utf8(&listing.stdout)?)
        .map_err(anyhow::Error::msg)?;
    let wait = deadline
        .checked_duration_since(std::time::Instant::now())
        .filter(|delay| !delay.is_zero())
        .context("native input verification exceeded its cutoff")?;
    let manifest = cockpit_git::read_verified_exact_blob_with_git(
        &request.git,
        &request.repo,
        entry.oid(),
        entry.size(),
        wait,
    )?;
    let lock_source = format!("{}:Cargo.lock", request.head);
    let lock = probe(
        &["--no-replace-objects", "cat-file", "blob", &lock_source],
        1024 * 1024,
    )?;
    ensure!(
        lock.status.success() && lock.stderr.is_empty(),
        "committed Cargo.lock bytes unavailable"
    );
    let digest = Digest::sha256_bytes(&lock.stdout).to_string();
    use cockpit_cli::release_cargo_configuration::read_diagnostic_regular;
    ensure!(
        read_diagnostic_regular(
            &request.repo,
            &request.repo.join(REGISTERED_GATE_PATH),
            u64::try_from(manifest.len())?
        )? == manifest
            && read_diagnostic_regular(
                &request.repo,
                &request.repo.join("Cargo.lock"),
                u64::try_from(lock.stdout.len())?
            )? == lock.stdout
            && Digest::sha256_bytes(&manifest).as_str() == request.manifest_digest
            && digest == request.lock_digest,
        "native tests require the approved committed manifest and lock, not mutable checkout bytes"
    );
    Ok((manifest, digest, config))
}

fn phase_deadline(budget: Duration, owner: Option<Instant>) -> Result<Instant> {
    let now = Instant::now();
    let deadline = now
        .checked_add(budget)
        .context("native stage deadline is not representable")?;
    let deadline = owner.map_or(deadline, |cutoff| deadline.min(cutoff));
    ensure!(deadline > now, "native Release owner deadline exhausted");
    Ok(deadline)
}

fn run_local_native(
    request: &LocalNativeRequest,
    owner: Option<Instant>,
) -> Result<serde_json::Value> {
    let tool_pins_match = || -> Result<bool> {
        let rustc = crate::native_gate_execution::registered_test_environment::sibling_compiler(
            &request.cargo,
        );
        #[cfg(windows)]
        for path in [
            &request.repo,
            &request.git,
            &request.cargo,
            &request.cargo_home,
            &request.scratch,
            &rustc,
        ]
        .into_iter()
        .chain(request.suite_tool_dir.iter())
        .chain(request.windows_workflow.iter())
        {
            ensure!(
                windows_drive_path::canonical_exact(path)? == *path,
                "native Windows canonical path changed after admission"
            );
        }
        Ok(rustc.canonicalize()? == rustc
            && cockpit_release::manifest::sha256_file(&rustc)? == request.rustc_sha256
            && cockpit_release::manifest::sha256_file(&request.cargo)? == request.cargo_sha256
            && cockpit_release::manifest::sha256_file(&request.git)? == request.git_sha256)
    };
    let _guard = cockpit_verification::composition::OwnerInterruptionGuard::install()
        .map_err(anyhow::Error::from)?;
    let lane =
        NativeReleaseTestLane::parse(&request.target).context("unknown native Release lane")?;
    ensure!(
        lane.matches_current_process(),
        "native Release OS/architecture/ABI does not match the selected lane"
    );
    ensure!(
        request.repo.is_absolute()
            && request.repo.canonicalize()? == request.repo
            && request.cargo.is_absolute()
            && request.cargo.canonicalize()? == request.cargo
            && request.git.is_absolute()
            && request.git.canonicalize()? == request.git
            && !request.git.starts_with(&request.repo)
            && !request.cargo.starts_with(&request.repo)
            && !request.scratch.canonicalize()?.starts_with(&request.repo)
            && !request.repo.starts_with(request.scratch.canonicalize()?)
            && tool_pins_match()?,
        "native tests need detached source, separate tool paths and the approved Cargo digest"
    );
    let path = platform_suite::native_path(request)?;
    let phase_budget = Duration::from_secs(cockpit_verification::MAX_ALLOWED_EXECUTION_SECONDS);
    let source_deadline = phase_deadline(phase_budget, owner)?;
    let before = cockpit_git::with_observation_deadline(source_deadline, || {
        capture_native_inputs(request, source_deadline)
    })?;
    let manifest = load_manifest(&before.0).map_err(|error| anyhow!("{error:?}"))?;
    let route = plan_gate_route(
        &manifest,
        &GatePlanInput {
            base_revision: request.base.clone(),
            head_revision: request.head.clone(),
            stage: "release".into(),
            risk: "high".into(),
            manifest_digest: request.manifest_digest.clone(),
            ..GatePlanInput::default()
        },
    )
    .map_err(|error| anyhow!("{error:?}"))?;
    let roles = select_registered_native_cargo(
        lane,
        &request.head,
        &request.tree,
        &request.base,
        &before.0,
        &route,
    )?;
    let applicable = registered_full_release_native_gates(&manifest, &route, lane.os())
        .map_err(|error| anyhow!("{error:?}"))?;
    if request.native_index {
        let rows = applicable
            .iter()
            .map(|gate| {
                let producer = if lane.os() == "macos"
                    && gate.id == cockpit_verification::gate_plan::WORKSPACE_CLIPPY_ID
                    && super::registered_mac_workspace_precompile(&roles)
                {
                    "mac_workspace_precompile"
                } else if lane.os() == "linux"
                    && gate.id == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_ID
                {
                    "linux_owned_workspace"
                } else {
                    "registered_native_gate"
                };
                serde_json::json!({"id":gate.id,"producer":producer})
            })
            .collect::<Vec<_>>();
        let post = phase_deadline(phase_budget, owner)?;
        ensure!(
            !rows.is_empty()
                && tool_pins_match()?
                && before == capture_native_inputs(request, post)?,
            "native Gate index lost its exact candidate binding"
        );
        return Ok(serde_json::json!({
            "schemaVersion":1,"kind":"release_tests_native_index",
            "identityClass":"local_plan_only","providerVerified":false,
            "complete":false,"formalAcceptance":false,
            "base":request.base,"head":request.head,"tree":request.tree,
            "target":lane.target(),"manifestDigest":request.manifest_digest,"lockDigest":before.1,
            "gatePlanDigest":route.receipt_digest,"registeredRows":rows,
        }));
    }
    let phase_root = tempfile::tempdir_in(&request.scratch)?;
    let audit = |all: bool| -> Result<()> {
        let check = |argv| {
            crate::native_gate_execution::cargo_configuration::audit_invocation_scope(
                &request.repo,
                phase_root.path(),
                argv,
            )
        };
        if all {
            for gate in &applicable {
                check(&gate.command)?;
            }
        } else {
            let gate = applicable
                .iter()
                .find(|gate| Some(gate.id.as_str()) == request.gate.as_deref())
                .context("native gate is absent from candidate manifest")?;
            check(&gate.command)?;
        }
        Ok(())
    };
    audit(request.native_suite)?;
    let result = if request.native_suite {
        #[cfg(windows)]
        let retain_catalog_scratch = std::cell::Cell::new(false);
        #[cfg(windows)]
        let catalog_observation = |proof: Result<bool>| {
            if proof.as_ref().is_err_and(|error| {
                error
                    .downcast_ref::<platform_suite::UnconfirmedCatalogCleanup>()
                    .is_some()
            }) {
                retain_catalog_scratch.set(true);
            }
            proof
        };
        #[cfg(windows)]
        let catalog = if request.windows_target_catalog {
            let proof = (|| {
                let deadline = phase_deadline(Duration::from_secs(60), owner)?;
                if before != capture_native_inputs_inner(request, deadline, true)? {
                    return Ok(false);
                }
                let observed = platform_suite::read_windows_target_catalog(
                    request,
                    phase_root.path(),
                    deadline,
                )?;
                Ok(observed
                    && tool_pins_match()?
                    && before == capture_native_inputs_inner(request, deadline, true)?)
            })();
            match catalog_observation(proof) {
                Ok(observed) => observed,
                Err(error) => {
                    if retain_catalog_scratch.get() {
                        let _retained = phase_root.keep();
                        eprintln!("Windows catalog cleanup unknown; diagnostic scratch retained");
                    }
                    return Err(error);
                }
            }
        } else {
            false
        };
        let suite_result = platform_suite::execute(
            request,
            lane,
            phase_root.path(),
            owner,
            #[cfg(windows)]
            |deadline| {
                if !catalog {
                    return false;
                }
                let proof = (|| {
                    Ok(tool_pins_match()?
                        && before == capture_native_inputs_inner(request, deadline, true)?
                        && platform_suite::windows_catalog_inputs_match(request, deadline)?)
                })();
                matches!(catalog_observation(proof), Ok(true))
            },
        );
        #[cfg(windows)]
        if retain_catalog_scratch.get() {
            let _retained = phase_root.keep();
            eprintln!("Windows catalog cleanup unknown; diagnostic scratch retained");
            return suite_result
                .and_then(|_| Err(platform_suite::UnconfirmedCatalogCleanup.into()));
        }
        let mut terminal = suite_result?;
        if lane.os() == "macos" {
            terminal["registeredPrecompileGate"] = serde_json::json!(
                super::registered_mac_workspace_precompile(&roles).then_some("workspace_clippy")
            );
        }
        terminal
    } else {
        let gate_id = request
            .gate
            .as_deref()
            .context("select a specific canonical Gate or the typed platform suite")?;
        ensure!(
            applicable.iter().any(|gate| gate.id == gate_id),
            "the requested ID is not an applicable native Gate of the committed Release plan"
        );
        #[cfg(target_os = "linux")]
        let result = if gate_id == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_ID {
            let seconds = request
                .workspace_suite_seconds
                .context("Linux workspace requires the reviewed CI step budget from its parent")?;
            let deadline = phase_deadline(Duration::from_secs(seconds), owner)?;
            for (key, _) in std::env::vars_os() {
                ensure!(
                    matches!(
                        key.to_str(),
                        Some(
                            "PATH"
                                | "HOME"
                                | "TMPDIR"
                                | "TMP"
                                | "TEMP"
                                | "CARGO_HOME"
                                | "CARGO_NET_OFFLINE"
                                | "CARGO_TARGET_DIR"
                                | "RUSTFLAGS"
                                | "RUSTC"
                        )
                    ),
                    "Linux workspace requires the existing owner under its cleared diagnostic environment"
                );
            }
            ensure!(
                std::env::var_os("PATH").as_ref() == Some(&path)
                    && std::env::var_os("CARGO_HOME").as_deref() == Some(request.cargo_home.as_os_str())
                    && std::env::var_os("CARGO_NET_OFFLINE").as_deref() == Some(std::ffi::OsStr::new("true"))
                    && std::env::var_os("RUSTFLAGS").as_deref() == Some(std::ffi::OsStr::new("-D warnings"))
                    && std::env::var_os("RUSTC").as_deref() == Some(
                        crate::native_gate_execution::registered_test_environment::sibling_compiler(&request.cargo).as_os_str())
                    && std::env::var_os("CARGO_TARGET_DIR").as_deref() == Some(request.scratch.join("target").as_os_str())
                    && ["HOME", "TMPDIR", "TMP", "TEMP"].iter().all(|name| {
                        std::env::var_os(name).map(std::path::PathBuf::from).is_some_and(|p| {
                            p.is_absolute() && p.starts_with(&request.scratch)
                                && p.canonicalize().is_ok_and(|canonical| canonical == p)
                        })
                    }),
                "Linux workspace launcher environment does not match the pinned tools and isolated cache"
            );
            serde_json::to_value(run_linux_owned_workspace(
                &roles,
                &request.repo,
                &phase_root,
                deadline,
            )?)?
        } else {
            serde_json::to_value(run_local_registered_cargo_gate(
                &roles,
                &request.repo,
                gate_id,
                NativeTestScratch {
                    root: &phase_root,
                    cargo: &request.cargo,
                    offline_cargo_home: &request.cargo_home,
                    pinned_path: &path,
                    deadline: phase_deadline(phase_budget, owner)?,
                },
            )?)?
        };
        #[cfg(not(target_os = "linux"))]
        let result = serde_json::to_value(run_local_registered_cargo_gate(
            &roles,
            &request.repo,
            gate_id,
            NativeTestScratch {
                root: &phase_root,
                cargo: &request.cargo,
                offline_cargo_home: &request.cargo_home,
                pinned_path: &path,
                deadline: phase_deadline(phase_budget, owner)?,
            },
        )?)?;
        result
    };
    audit(request.native_suite)?;
    let post = phase_deadline(phase_budget, owner)?;
    ensure!(
        before
            == cockpit_git::with_observation_deadline(post, || capture_native_inputs(
                request, post
            ))?
            && tool_pins_match()?,
        "native test input fence did not hold through execution"
    );
    phase_root.close()?;
    Ok(serde_json::json!({
        "schemaVersion": 1,
        "kind": "release_tests_native_diagnostic_component",
        "identityClass": "local_observed_child",
        "providerVerified": false,
        "complete": false,
        "formalAcceptance": false,
        "base": request.base, "head": request.head, "tree": request.tree,
        "target": lane.target(), "gate": request.gate, "lockDigest": before.1,
        "requiredNativeGateIds": applicable.iter().map(|gate| gate.id.as_str()).collect::<Vec<_>>(),
        "terminal": result,
    }))
}

pub(in crate::native_gate_execution) fn run(arguments: impl IntoIterator<Item = OsString>) -> i32 {
    use clap::Parser as _;
    let argv = std::iter::once(OsString::from(
        "__repository-gate-execute --release-tests-native-local",
    ))
    .chain(arguments);
    match LocalNativeRequest::try_parse_from(argv)
        .map_err(anyhow::Error::from)
        .and_then(|request| {
            #[cfg(windows)]
            let request = admit_paths(request)?;
            if request.native_all {
                native_ledger::run(request)
            } else {
                run_local_native(&request, None)
            }
        }) {
        Ok(result) => {
            println!("{result}");
            0
        }
        Err(error) => {
            eprintln!("Release tests-only native gate blocked: {error:#}");
            1
        }
    }
}

#[cfg(test)]
#[test]
fn workspace_clippy_dispatches_native_clippy_only_on_linux_and_windows() {
    let bytes = cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST;
    let manifest = load_manifest(bytes).unwrap();
    let route = plan_gate_route(
        &manifest,
        &GatePlanInput {
            base_revision: "a".repeat(40),
            head_revision: "b".repeat(40),
            stage: "release".into(),
            risk: "high".into(),
            manifest_digest: Digest::sha256_bytes(bytes).to_string(),
            ..GatePlanInput::default()
        },
    )
    .unwrap();
    for lane in NativeReleaseTestLane::registered() {
        let roles = select_registered_native_cargo(
            lane,
            &route.head_revision,
            &"c".repeat(40),
            &route.base_revision,
            bytes,
            &route,
        )
        .expect("native required routes")
        .requires_existing_native_handler;
        let mut clippy = roles
            .into_iter()
            .find(|row| row.id == "workspace_clippy")
            .unwrap();
        assert_eq!(
            super::registered_native_clippy(lane, &clippy),
            lane.os() != "macos",
            "{}",
            lane.target(),
        );
        clippy.argv.push("--all-features".into());
        assert!(!is_canonical_native_clippy(&clippy), "{}", lane.target());
    }
}
