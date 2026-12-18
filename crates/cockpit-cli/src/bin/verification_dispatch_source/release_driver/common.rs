use super::{CAP, Lane, Result, args, evidence_only, path_arg, required, staging::Tools};
use anyhow::{Context, ensure};
use cockpit_core::Digest;
use serde_json::{Value, json};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::{
    env, fs,
    io::{Seek, Write},
    path::{Path, PathBuf},
    process::Command,
};

fn git(lane: &Lane, root: &Path) -> Result<Command> {
    let mut git = lane.command(&lane.git, root)?;
    git.env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args([
            "--no-replace-objects",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
        ]);
    Ok(git)
}

fn prepare_role(lane: &Lane) -> Result<(PathBuf, String)> {
    let root = lane.path("source-role");
    let mut clone = git(lane, lane.scratch.path())?;
    clone
        .args([
            "-c",
            "protocol.allow=never",
            "-c",
            "protocol.file.allow=always",
            "clone",
            "--quiet",
            "--local",
            "--no-hardlinks",
            "--no-checkout",
            "--no-tags",
            "--reject-shallow",
            "--template=",
            "--",
        ])
        .arg(&lane.source)
        .arg(&root);
    lane.capture(clone, "prepare private independent source role")?;
    #[cfg(unix)]
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700))?;
    let mut remove = git(lane, &root)?;
    remove.args(["remote", "remove", "origin"]);
    lane.capture(remove, "remove source role external origin")?;
    let mut checkout = git(lane, &root)?;
    checkout.args([
        "checkout",
        "--quiet",
        "--detach",
        required(&lane.scope, "head")?,
    ]);
    lane.capture(checkout, "detach source role on exact candidate")?;
    let config = role_config(&root)?;
    Ok((root, config))
}

fn role_config(root: &Path) -> Result<String> {
    ensure!(
        root.canonicalize()? == root && root.is_dir(),
        "source role is not an independent checkout"
    );
    for rel in [
        "objects/info/alternates",
        "objects/info/http-alternates",
        "config.worktree",
        "commondir",
    ] {
        ensure!(
            root.join(".git")
                .join(rel)
                .symlink_metadata()
                .is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound),
            "source role has an unexpected Git storage or configuration source"
        );
    }
    Lane::digest(&root.join(".git/config"))
}

fn same_component(lane: &Lane, value: &Value) -> bool {
    evidence_only(value)
        && [
            ("base", "candidateBase"),
            ("head", "candidateHead"),
            ("tree", "candidateTree"),
            ("manifestDigest", "manifestDigest"),
            ("lockDigest", "lockDigest"),
        ]
        .into_iter()
        .all(|(expected, key)| {
            lane.scope[expected].is_string() && lane.scope[expected] == value[key]
        })
}

fn source(lane: &Lane, tools: &Tools) -> Result<Value> {
    let (role, config) = prepare_role(lane)?;
    let shadow = tools.binary("cockpit-runtime-shadow-policy");
    let runtime_digest = Lane::digest(&tools.runtime)?;
    let shadow_digest = Lane::digest(&shadow)?;
    let base = required(&lane.scope, "base")?;
    let head = required(&lane.scope, "head")?;
    let tree = required(&lane.scope, "tree")?;
    let mut worker = lane.command(&tools.runtime, &lane.source)?;
    worker
        .env("RUSTUP_HOME", &lane.rustup)
        .args([
            "__release-tests-source-diagnostic",
            "--local-component",
            "--repo",
        ])
        .arg(&lane.source)
        .args(["--base", base, "--head", head, "--tree", tree, "--cargo"])
        .arg(&lane.cargo)
        .arg("--cargo-home")
        .arg(lane.path("cargo-home"))
        .arg("--rustup-home")
        .arg(&lane.rustup)
        .args(["--owner-deadline-unix", &lane.expires.to_string()])
        .arg("--source-role-checkout")
        .arg(&role)
        .args([
            "--source-runtime-sha256",
            &runtime_digest,
            "--source-shadow-sha256",
            &shadow_digest,
        ]);
    let captured = lane.capture(worker, "registered Release source tests")?;
    let report: Value = serde_json::from_slice(&captured)?;
    ensure!(
        same_component(lane, &report)
            && report["kind"] == "release_tests_source_diagnostic_component"
            && report["anyGateFailed"] == false
            && report["sourceComponentComplete"] == true,
        "registered Release source test terminal incomplete"
    );
    let parent = tools.binary("cockpit-release-tests-owner");
    let parent_digest = Lane::digest(&parent)?;
    let mut verify = lane.command(&parent, &lane.source)?;
    verify
        .args(["--verify-local-source-terminal", "--repo"])
        .arg(&lane.source)
        .args([
            "--base",
            base,
            "--head",
            head,
            "--tree",
            tree,
            "--manifest-digest",
            required(&lane.scope, "manifestDigest")?,
            "--lock-digest",
            required(&lane.scope, "lockDigest")?,
            "--runtime",
        ])
        .arg(&tools.runtime)
        .args(["--runtime-sha256", &runtime_digest]);
    let mut input = tempfile::tempfile_in(lane.scratch.path())?;
    input.write_all(&captured)?;
    input.rewind()?;
    let remaining = lane
        .deadline
        .checked_duration_since(std::time::Instant::now())
        .context("Release owner cutoff expired before source readback")?;
    let verified = cockpit_agent::run_bounded_prepared_input(verify, input, remaining, CAP, CAP)?;
    ensure!(
        verified.status.success()
            && Lane::digest(&tools.runtime)? == runtime_digest
            && Lane::digest(&shadow)? == shadow_digest
            && Lane::digest(&parent)? == parent_digest
            && role_config(&role)? == config,
        "Release source terminal readback or custody refused"
    );
    let verified: Value = serde_json::from_slice(&verified.stdout)?;
    ensure!(
        verified["kind"] == "release_tests_owned_source_only"
            && evidence_only(&verified)
            && verified["commonGateComplete"] == true
            && verified["base"] == lane.scope["base"]
            && verified["source"] == lane.scope["head"]
            && verified["tree"] == lane.scope["tree"]
            && verified["manifestDigest"] == lane.scope["manifestDigest"]
            && verified["lockDigest"] == lane.scope["lockDigest"],
        "missing typed Release source-gate completion"
    );
    Ok(verified)
}

fn proof_pins(report: &Value, root: &Path, rustup_digest: &str) -> Result<(PathBuf, String)> {
    let items = report["tools"]
        .as_array()
        .context("missing proof tool facts")?;
    ensure!(
        items.len() == 5,
        "incomplete pinned Release proof tool stage"
    );
    let mut seen = std::collections::BTreeSet::new();
    let mut verifier = None;
    for item in items {
        let id = required(item, "id")?;
        let sha = required(item, "sha256")?;
        let path = PathBuf::from(required(item, "path")?);
        ensure!(
            matches!(
                id,
                "verus" | "z3" | "proofCargo" | "proofRustc" | "proofRustup"
            ) && (id != "proofRustup"
                || (path == root.join("rustup-bin/rustup") && sha == rustup_digest))
                && seen.insert(id)
                && path.starts_with(root)
                && format!("sha256:{}", Lane::digest(&path)?) == sha,
            "proof tool identity, location or bytes differ"
        );
        if id == "verus" {
            verifier = Some((path, sha.to_owned()));
        }
    }
    verifier.context("pinned Verus missing")
}

fn proofs(lane: &Lane, tools: &Tools) -> Result<Value> {
    let tool = tools.binary("cockpit-hci-formal");
    let formal_digest = Lane::digest(&tool)?;
    let tool_root = lane.path("proof");
    fs::create_dir(&tool_root)?;
    #[cfg(unix)]
    fs::set_permissions(&tool_root, fs::Permissions::from_mode(0o700))?;
    let rustup = crate::executable("rustup")
        .map_err(anyhow::Error::msg)?
        .canonicalize()?;
    ensure!(
        !rustup.starts_with(&lane.source) && !rustup.starts_with(&lane.controller),
        "foreign Rustup in Release proof staging"
    );
    let rustup_digest = format!("sha256:{}", Lane::digest(&rustup)?);
    let mut stage = lane.command(&tool, &lane.source)?;
    stage
        .env(
            "PATH",
            env::join_paths([
                rustup.parent().context("Rustup parent missing")?,
                Path::new("/usr/bin"),
                Path::new("/bin"),
            ])?,
        )
        .arg("--stage-release-tests-proof-tools")
        .arg(&tool_root)
        .arg(lane.expires.to_string())
        .arg(&rustup)
        .arg(&rustup_digest);
    let prepared: Value = serde_json::from_slice(
        &lane.capture(stage, "pinned Verus/solver/private toolchain provisioning")?,
    )?;
    ensure!(
        prepared["kind"] == "release_tests_prepared_proof_tools"
            && prepared["formalAcceptance"] == false
            && prepared["providerVerified"] == false
            && required(&prepared, "toolRoot")?
                == tool_root.to_str().context("invalid proof root")?
            && format!("sha256:{}", Lane::digest(&rustup)?) == rustup_digest,
        "unexpected Release proof tool staging receipt"
    );
    let (verus, digest) = proof_pins(&prepared, &tool_root, &rustup_digest)?;
    let mut schedule = lane.command(&tool, &lane.source)?;
    schedule.arg("--describe-release-tests-proof-schedule");
    let schedule: Value = serde_json::from_slice(
        &lane.capture(schedule, "candidate registered Release proof schedule")?,
    )?;
    ensure!(
        schedule["kind"] == "release_tests_registered_proof_schedule"
            && schedule["formalAcceptance"] == false,
        "wrong native proof schedule kind"
    );
    let mut command = lane.command(&tool, &lane.source)?;
    let mut argv = args(["--observe-release-test-only"]);
    argv.push(path_arg(&lane.source));
    argv.extend(args([
        required(&lane.scope, "base")?,
        required(&lane.scope, "head")?,
        required(&lane.scope, "tree")?,
        required(&lane.scope, "manifestDigest")?,
        required(&lane.scope, "lockDigest")?,
    ]));
    argv.extend([
        path_arg(&verus),
        path_arg(&tool_root),
        digest.into(),
        rustup_digest.clone().into(),
    ]);
    command.args(argv);
    let observed: Value = serde_json::from_slice(
        &lane.capture(command, "complete registered Release Verus phases")?,
    )?;
    proof_pins(&prepared, &tool_root, &rustup_digest)?;
    ensure!(
        formal_digest == Lane::digest(&tool)?
            && same_component(lane, &observed)
            && observed["kind"] == "release_tests_proof_diagnostic_component"
            && observed["proofComponentComplete"] == true,
        "incomplete Release Verus terminal"
    );
    let wanted = schedule["rows"]
        .as_array()
        .context("missing registered proof rows")?;
    let got = observed["rows"]
        .as_array()
        .context("missing observed proof rows")?;
    ensure!(
        !wanted.is_empty() && wanted.len() == got.len(),
        "registered Release proof count differs"
    );
    let mut seen = std::collections::BTreeSet::new();
    for (plan, result) in wanted.iter().zip(got) {
        let id = required(plan, "id")?;
        let scheduled = plan["phases"]
            .as_array()
            .context("missing scheduled proof phases")?;
        let executed = result["phases"]
            .as_array()
            .context("missing observed proof phases")?;
        ensure!(
            result["id"] == id
                && seen.insert(id)
                && !scheduled.is_empty()
                && scheduled.len() == executed.len(),
            "missing, repeated or wrong proof phases"
        );
        for (phase, terminal) in scheduled.iter().zip(executed) {
            let digest = required(terminal, "verdictDigest")?;
            ensure!(
                phase.is_string()
                    && *phase == terminal["phase"]
                    && digest.parse::<Digest>().is_ok(),
                "unbound Release proof phase"
            );
        }
    }
    Ok(
        json!({"observedProofs":got.len(),"proofScheduleDigest":Digest::sha256_bytes(&serde_json::to_vec(&schedule)?)}),
    )
}

pub(super) fn run(lane: &Lane, tools: &Tools) -> Result<Value> {
    Ok(json!({"source":source(lane,tools)?,"proofs":proofs(lane,tools)?}))
}
