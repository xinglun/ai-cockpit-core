use anyhow::{Result, bail, ensure};
use clap::Parser;
use cockpit_core::Digest;
use cockpit_verification::gate_plan::{
    GateDefinition, REGISTERED_REPOSITORY_GATE_MANIFEST, full_gate_inventory, load_manifest,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

const COMPONENT: &str = "release_tests_source_diagnostic_component";
const SOURCE_ROLE_UNAVAILABLE: &str = "unattached_source_no_terminal_records";
const MAX_COMPONENT_BYTES: usize = 512 * 1024;

#[derive(Clone, Copy)]
pub(super) struct Scope<'a> {
    pub(super) repository: &'a Path,
    pub(super) base: &'a str,
    pub(super) head: &'a str,
    pub(super) tree: &'a str,
    pub(super) manifest: &'a [u8],
    pub(super) lock: &'a [u8],
    pub(super) runtime: &'a Path,
    pub(super) runtime_digest: &'a str,
    pub(super) deadline: Instant,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Component {
    schema_version: u32,
    kind: String,
    identity_class: String,
    provider_verified: bool,
    complete: bool,
    formal_acceptance: bool,
    candidate_base: String,
    candidate_head: String,
    candidate_tree: String,
    manifest_digest: String,
    lock_digest: String,
    strict_source_policy: Value,
    registered_rows: Vec<Value>,
}

fn pinned_runtime(scope: Scope<'_>) -> Result<()> {
    ensure!(
        scope.runtime.is_absolute()
            && scope.runtime.canonicalize()? == scope.runtime
            && !scope.runtime.starts_with(scope.repository)
            && fs::symlink_metadata(scope.runtime)?.is_file()
            && cockpit_release::manifest::sha256_file(scope.runtime)? == scope.runtime_digest
            && Instant::now() < scope.deadline,
        "source applicability reader does not have the same pinned Runtime"
    );
    Ok(())
}

fn recheck_not_applicable(scope: Scope<'_>, gate: &GateDefinition, row: &Value) -> Result<()> {
    ensure!(
        gate.native_evidence.is_empty() && row["coverageClaimed"] == false,
        "unavailable source row claimed coverage or does not belong to common tests"
    );
    if row["notApplicableReason"] == SOURCE_ROLE_UNAVAILABLE {
        let registry = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST)
            .map_err(|error| anyhow::anyhow!("{error:?}"))?;
        let canonical = registry
            .gates
            .iter()
            .find(|definition| definition.id == "docs_closed_work_item_promotion");
        ensure!(
            canonical.is_some_and(|definition| definition.id == gate.id && definition.command == gate.command)
                && cockpit_verification::documentation_reader::source_only_terminal_records_unavailable(scope.repository)
                && *row == json!({
                    "id":gate.id, "state":"not_applicable",
                    "notApplicableReason":SOURCE_ROLE_UNAVAILABLE, "coverageClaimed":false,
                }),
            "documentation scope is not the existing unattached-source case"
        );
        return Ok(());
    }
    ensure!(
        row["exitCode"] == 3 && row["historicalEvaluation"].is_object(),
        "not-applicable historical row lost its observed evaluator exit or evidence"
    );
    let mut proof = tempfile::tempfile()?;
    serde_json::to_writer(
        &mut proof,
        &json!({
            "gate":gate, "exitCode":3,
            "stdout":serde_json::to_string(&row["historicalEvaluation"])?,
            "stderr":"",
        }),
    )?;
    proof.flush()?;
    proof.rewind()?;
    pinned_runtime(scope)?;
    let mut command = Command::new(scope.runtime);
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .current_dir(scope.repository)
        .args(["__verify-historical-unavailable", "--repo"])
        .arg(scope.repository);
    let output = cockpit_agent::run_bounded_prepared_input_until(
        command,
        proof,
        scope.deadline,
        64 * 1024,
        16 * 1024,
    )?;
    ensure!(
        output.status.success() && output.stderr.is_empty(),
        "registered historical applicability did not verify independently"
    );
    let mut verified: Value = serde_json::from_slice(&output.stdout)?;
    ensure!(
        verified.is_object()
            && verified["coverageClaimed"] == false
            && verified["state"] == "not_applicable",
        "configured, incomplete, or unregistered corpus does not qualify"
    );
    verified["id"] = json!(gate.id);
    verified["exitCode"] = json!(3);
    ensure!(
        verified == *row,
        "owned child and canonical historical applicability result disagree"
    );
    pinned_runtime(scope)
}

pub(super) fn decode_component(bytes: &[u8], scope: Scope<'_>) -> Result<Value> {
    ensure!(
        !bytes.is_empty() && bytes.len() <= MAX_COMPONENT_BYTES,
        "source terminal exceeds its evidence scope"
    );
    pinned_runtime(scope)?;
    let component: Component = serde_json::from_slice(bytes)?;
    ensure!(
        component.schema_version == 1
            && component.kind == COMPONENT
            && component.identity_class == "local_observed_child"
            && !component.provider_verified
            && !component.complete
            && !component.formal_acceptance
            && component.candidate_base == scope.base
            && component.candidate_head == scope.head
            && component.candidate_tree == scope.tree
            && component.manifest_digest == Digest::sha256_bytes(scope.manifest).as_str()
            && component.lock_digest == Digest::sha256_bytes(scope.lock).as_str()
            && component.strict_source_policy["state"] == "observed"
            && component.strict_source_policy["stdoutDigest"]
                .as_str()
                .is_some_and(|digest| {
                    digest.strip_prefix("sha256:").is_some_and(|hex| {
                        hex.len() == 64
                            && hex
                                .bytes()
                                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                    })
                }),
        "owned source component failed, changed scope or claimed unrelated authority"
    );
    let manifest = load_manifest(scope.manifest).map_err(|error| anyhow::anyhow!("{error:?}"))?;
    let (_, execution_order) =
        full_gate_inventory(&manifest).map_err(|error| anyhow::anyhow!("{error:?}"))?;
    ensure!(
        !execution_order.is_empty()
            && component
                .registered_rows
                .iter()
                .map(|row| row["id"].as_str())
                .eq(execution_order.iter().map(|id| Some(id.as_str()))),
        "source child returned incomplete or reordered canonical Release gates"
    );
    let definitions = manifest
        .gates
        .iter()
        .map(|gate| (gate.id.as_str(), gate))
        .collect::<BTreeMap<_, _>>();
    let common_expected = definitions
        .values()
        .filter(|gate| gate.native_evidence.is_empty())
        .count();
    let mut observed = Vec::new();
    let mut not_applicable = Vec::new();
    let mut pending = Vec::new();
    let mut common_pending = Vec::new();
    for (id, row) in execution_order.into_iter().zip(component.registered_rows) {
        let gate = definitions[id.as_str()];
        match row["state"].as_str() {
            Some("observed") => {
                ensure!(
                    gate.native_evidence.is_empty()
                        && row["exitCode"] == 0
                        && row.get("notApplicableReason").is_none(),
                    "observed source row has an invalid native owner, phase exit or applicability claim"
                );
                observed.push(id);
            }
            Some("not_applicable") => {
                recheck_not_applicable(scope, gate, &row)?;
                not_applicable.push(row);
            }
            Some("not_run") => {
                if gate.native_evidence.is_empty() {
                    common_pending.push(id.clone());
                }
                pending.push(id);
            }
            Some("failed") => bail!("source child reported a failed registered Gate: {id}"),
            _ => bail!("source child returned an unknown Gate state: {id}"),
        }
    }
    ensure!(
        !observed.is_empty()
            && common_expected > 0
            && common_expected == observed.len() + not_applicable.len() + common_pending.len(),
        "common Gate denominator is missing or has unaccounted rows"
    );
    let common_complete =
        common_pending.is_empty() && observed.len() + not_applicable.len() == common_expected;
    pinned_runtime(scope)?;
    Ok(json!({
        "kind":"release_tests_owned_source_only",
        "source":scope.head,"base":scope.base,"tree":scope.tree,
        "manifestDigest":component.manifest_digest,"lockDigest":component.lock_digest,
        "ownedOutputDigest":Digest::sha256_bytes(bytes).as_str(),
        "commonGateExpected":common_expected,"commonGateObserved":observed.len(),
        "commonGateNotApplicable":not_applicable.len(),"commonGateComplete":common_complete,
        "observed":observed,"notApplicable":not_applicable,"notRun":pending,"commonNotRun":common_pending,
        "proofs":"not_run","native":"not_run","providerVerified":false,"complete":false,"formalAcceptance":false
    }))
}

#[derive(Parser)]
struct LocalReadbackArgs {
    #[arg(long)]
    repo: PathBuf,
    #[arg(long)]
    base: String,
    #[arg(long)]
    head: String,
    #[arg(long)]
    tree: String,
    #[arg(long)]
    manifest_digest: String,
    #[arg(long)]
    lock_digest: String,
    #[arg(long)]
    runtime: PathBuf,
    #[arg(long)]
    runtime_sha256: String,
}

fn local_candidate(args: &LocalReadbackArgs, deadline: Instant) -> Result<(Vec<u8>, Vec<u8>)> {
    let oid = |value: &str| {
        value.len() == 40
            && value.bytes().any(|b| b != b'0')
            && value
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    };
    let line = |argv: &[&str]| super::source::git_line(&args.repo, argv, deadline);
    let git = |argv: &[&str]| super::source::git(&args.repo, argv, deadline);
    ensure!(
        args.repo.is_absolute()
            && args.repo.canonicalize()? == args.repo
            && [&args.base, &args.head, &args.tree]
                .iter()
                .all(|value| oid(value))
            && Path::new(&line(&["rev-parse", "--show-toplevel"])?).canonicalize()? == args.repo
            && line(&["rev-parse", "--abbrev-ref", "HEAD"])? == "HEAD"
            && line(&["rev-parse", "--verify", "HEAD^{commit}"])? == args.head
            && line(&["rev-parse", "--verify", "HEAD^{tree}"])? == args.tree
            && git(&["merge-base", "--is-ancestor", &args.base, &args.head])?.is_empty()
            && git(&[
                "-c",
                "core.fsmonitor=false",
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all"
            ])?
            .is_empty(),
        "local owner readback requires exact clean detached B/C history"
    );
    let committed = |name: &str, digest: &str| -> Result<Vec<u8>> {
        let path = args.repo.join(name);
        let metadata = fs::symlink_metadata(&path)?;
        ensure!(
            metadata.is_file() && metadata.len() <= 1024 * 1024 && path.canonicalize()? == path,
            "local owner source input has invalid identity or length"
        );
        let object = format!("{}:{name}", args.head);
        let bytes = git(&["cat-file", "blob", &object])?;
        ensure!(
            Digest::sha256_bytes(&bytes).as_str() == digest && fs::read(path)? == bytes,
            "local owner source input differs from the reviewed committed bytes"
        );
        Ok(bytes)
    };
    Ok((
        committed(
            cockpit_verification::committed_gate_manifest::REGISTERED_GATE_PATH,
            &args.manifest_digest,
        )?,
        committed("Cargo.lock", &args.lock_digest)?,
    ))
}

pub(super) fn verify_local(arguments: impl Iterator<Item = OsString>) -> Result<Value> {
    let args = LocalReadbackArgs::try_parse_from(
        std::iter::once(OsString::from("--verify-local-source-terminal")).chain(arguments),
    )?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let (manifest, lock) = local_candidate(&args, deadline)?;
    let mut bytes = Vec::new();
    std::io::stdin()
        .lock()
        .take((MAX_COMPONENT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    let summary = decode_component(
        &bytes,
        Scope {
            repository: &args.repo,
            base: &args.base,
            head: &args.head,
            tree: &args.tree,
            manifest: &manifest,
            lock: &lock,
            runtime: &args.runtime,
            runtime_digest: &args.runtime_sha256,
            deadline,
        },
    )?;
    ensure!(
        (manifest, lock) == local_candidate(&args, deadline)?,
        "candidate changed during read-only terminal verification"
    );
    Ok(summary)
}
