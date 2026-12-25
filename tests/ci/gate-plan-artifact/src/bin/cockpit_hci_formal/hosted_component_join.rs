use super::*;
use std::{
    ffi::OsString,
    io::{Read, Write},
    time::Duration,
};

use super::native_verification_dispatch::parallel::RELEASE_PARALLEL_TARGETS;

const X64: &str = "x86_64-unknown-linux-gnu";
const MAC_LANES: [(&str, &str); 5] = [
    ("scanner", "mac-authority"),
    ("libraries", "mac-verification-role-libraries-docs"),
    ("rustdoc", "mac-verification-role-libraries-docs"),
    ("harness-a", "mac-verification-role-harness-a"),
    ("harness-b", "mac-verification-role-harness-b"),
];

#[derive(Clone, Copy)]
enum Native {
    Linux,
    Mac,
    Windows,
}

fn native(target: &str) -> Result<Native> {
    match target {
        X64 | "aarch64-unknown-linux-gnu" => Ok(Native::Linux),
        "x86_64-apple-darwin" | "aarch64-apple-darwin" => Ok(Native::Mac),
        "x86_64-pc-windows-msvc" => Ok(Native::Windows),
        _ => bail!("unregistered Release diagnostic target"),
    }
}

#[derive(Clone, Copy)]
struct Scope<'a> {
    candidate: &'a str,
    workflow: &'a str,
    target: &'a str,
    base: &'a str,
    tree: &'a str,
    manifest: &'a str,
    lock: &'a str,
    run: u64,
    attempt: u64,
}

impl Scope<'_> {
    fn identity(&self, row: &Value, run: &str, attempt: &str) -> bool {
        row["candidateSha"] == self.candidate
            && row["workflowSha"] == self.workflow
            && row[run] == self.run
            && row[attempt] == self.attempt
    }
}

fn digest(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

fn is_digest(value: &Value) -> bool {
    value
        .as_str()
        .and_then(|text| text.strip_prefix("sha256:"))
        .is_some_and(|hex| {
            hex.len() == 64
                && hex
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
}

fn read_receipt(root: &Path, relative: &str) -> Result<Option<Value>> {
    const LIMIT: u64 = 1024 * 1024;
    let path = root.join(relative);
    let metadata = match path.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    ensure!(
        metadata.is_file() && metadata.len() <= LIMIT && path.canonicalize()? == path,
        "diagnostic receipt is not a bounded regular file in provider custody"
    );
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == metadata.len(),
        "diagnostic receipt changed size"
    );
    Ok(Some(serde_json::from_slice(&bytes)?))
}

fn linux(row: &Value, scope: &Scope<'_>, target: &str, role: &str, registry: &Value) -> bool {
    let Some(entries) = registry["gates"].as_array() else {
        return false;
    };
    let Some(ids) = entries
        .iter()
        .map(|entry| entry["id"].as_str())
        .collect::<Option<BTreeSet<_>>>()
    else {
        return false;
    };
    let (Some(order), Some(rows)) = (
        row["executionOrder"].as_array(),
        row["gateObservations"].as_array(),
    ) else {
        return false;
    };
    row["schemaVersion"] == 1
        && row["kind"] == "linux_native_gate_component"
        && scope.identity(row, "runId", "runAttempt")
        && row["nativeTarget"] == target
        && row["mode"] == "release_tests"
        && row["componentRole"] == role
        && row["baseSha"] == scope.base
        && row["manifestDigest"] == scope.manifest
        && row["formalEvidence"] == false
        && row["gateCoverageComplete"] == true
        && row["cleanupUncertain"] == false
        && row["attributedCaseCounts"] == "not_observed"
        && !ids.is_empty()
        && order.len() == ids.len()
        && rows.len() == ids.len()
        && order
            .iter()
            .map(Value::as_str)
            .collect::<Option<BTreeSet<_>>>()
            .as_ref()
            == Some(&ids)
        && rows.iter().any(|entry| entry["state"] == "passed")
        && order.iter().zip(rows).all(|(id, entry)| {
            entry["id"] == *id
                && entry["kind"] == "diagnostic_native_gate"
                && entry["phase"] == "out"
                && entry["run"] == scope.run
                && entry["attempt"] == scope.attempt
                && (entry["state"] == "passed" && entry["exitCode"] == 0
                    || entry["state"] == "not_applicable"
                        && entry["reason"] == "unattached_source_no_terminal_records"
                        && matches!(
                            entry["id"].as_str(),
                            Some(
                                "docs_closed_work_item_promotion"
                                    | "docs_work_item_status_consistency"
                            )
                        )
                    || entry["state"] == "not_applicable"
                        && entry["exitCode"] == 3
                        && entry["coverageClaimed"] == false
                        && entry["reason"] == "optional_historical_corpus_not_configured"
                        && matches!(
                            entry["id"].as_str(),
                            Some(
                                "conformance_reference_file_inventory"
                                    | "evaluation_cognitive_benefit"
                            )
                        ))
        })
}

fn mac(row: &Value, scope: &Scope<'_>, lane: &str) -> bool {
    let Some(roster) = row["nativeRoster"].as_array() else {
        return false;
    };
    row["schemaVersion"] == 1
        && row["event"] == "native_verification_diagnostic"
        && scope.identity(row, "run", "attempt")
        && row["platform"] == scope.target
        && row["mode"] == "release_tests"
        && row["lane"] == lane
        && row["formalEvidence"] == false
        && row["verdict"] == "passed"
        && row["exitCode"] == 0
        && !roster.is_empty()
        && row["planned"].as_u64() == Some(roster.len() as u64)
        && row["observed"] == row["planned"]
}

fn windows(row: &Value, scope: &Scope<'_>) -> bool {
    let context = &row["context"];
    row["schemaVersion"] == 1
        && row["kind"] == "native_verification_diagnostic"
        && row["diagnosticOnly"] == true
        && row["formalEvidence"] == false
        && row["state"] == "passed"
        && scope.identity(context, "runId", "runAttempt")
        && context["platform"] == scope.target
        && context["mode"] == "release_tests"
        && row["nativeScope"]
            .as_array()
            .is_some_and(|roles| roles.len() == 3)
        && row["results"].as_array().is_some_and(|entries| {
            !entries.is_empty()
                && entries.iter().all(|entry| match entry["kind"].as_str() {
                    Some("native_command") => entry["state"] == "passed" && entry["exitCode"] == 0,
                    Some("native_gate") => entry["state"] == "passed",
                    Some("native_roster") => entry["state"] == "exact_disjoint_complete",
                    _ => false,
                })
        })
}

fn proof(row: &Value, scope: &Scope<'_>) -> bool {
    let observed = &row["observed"];
    let Some(rows) = observed["rows"].as_array() else {
        return false;
    };
    let required = selected_proofs(Route::Release, None)
        .into_iter()
        .map(|(id, registration)| {
            (
                id,
                proof_schedule::required_phases(registration)
                    .map(|phase| phase.name)
                    .collect::<Vec<_>>(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mut ordered = BTreeSet::new();
    row["kind"] == "hosted_release_proof_diagnostic_component"
        && scope.identity(row, "run", "attempt")
        && row["proofHost"] == X64
        && row["requestedTarget"] == scope.target
        && row["formalAcceptance"] == false
        && observed["schemaVersion"] == 1
        && observed["kind"] == "release_tests_proof_diagnostic_component"
        && observed["providerVerified"] == false
        && observed["complete"] == false
        && observed["formalAcceptance"] == false
        && observed["proofComponentComplete"] == true
        && observed["candidateHead"] == scope.candidate
        && observed["candidateBase"] == scope.base
        && observed["candidateTree"] == scope.tree
        && observed["manifestDigest"] == scope.manifest
        && observed["lockDigest"] == scope.lock
        && !required.is_empty()
        && rows.len() == required.len()
        && rows.iter().all(|entry| {
            let Some(id) = entry["id"].as_str() else {
                return false;
            };
            let (Some(phases), Some(expected)) = (entry["phases"].as_array(), required.get(id))
            else {
                return false;
            };
            ordered.insert(id)
                && entry["state"] == "observed"
                && phases.len() == expected.len()
                && phases.iter().zip(expected).all(|(phase, expected)| {
                    phase["phase"] == *expected && is_digest(&phase["verdictDigest"])
                })
        })
}

fn component(status: &str, evidence: Result<Option<bool>>) -> &'static str {
    match (status, evidence) {
        ("success", Ok(Some(true))) => "confirmed",
        ("success", Ok(None)) => "missing",
        ("success", _) => "invalid",
        ("skipped", _) => "skipped",
        ("cancelled", _) => "cancelled",
        ("failure", _) => "failed",
        _ => "unknown",
    }
}

fn every_parallel_host_confirmed(status: &BTreeMap<&str, &str>) -> bool {
    status.len() == RELEASE_PARALLEL_TARGETS.len()
        && RELEASE_PARALLEL_TARGETS
            .iter()
            .all(|(_, target)| status.get(target) == Some(&"confirmed"))
}

fn native_receipt(
    temp: &Path,
    directory: &str,
    native: Native,
    scope: &Scope<'_>,
    role: &str,
    registry: &Value,
) -> Result<Option<bool>> {
    let read = |name: &str| read_receipt(temp, &format!("{directory}/{name}"));
    match native {
        Native::Linux => Ok(read("component.json")?
            .as_ref()
            .map(|row| linux(row, scope, scope.target, role, registry))),
        Native::Windows => Ok(read("component.json")?
            .as_ref()
            .map(|row| windows(row, scope))),
        Native::Mac => {
            for (lane, directory) in MAC_LANES {
                match read(&format!("{directory}/{lane}.diagnostic.json"))? {
                    Some(row) if mac(&row, scope, lane) => (),
                    Some(_) => return Ok(Some(false)),
                    None => return Ok(None),
                }
            }
            Ok(Some(true))
        }
    }
}

fn observe(args: impl Iterator<Item = OsString>) -> Result<bool> {
    ensure!(
        args.count() == 0,
        "Release component join takes only hosted dispatch context"
    );
    let target = env::var("VERIFICATION_NATIVE_TARGET")?;
    let workspace =
        PathBuf::from(env::var_os("GITHUB_WORKSPACE").context("join source")?).canonicalize()?;
    let candidate = env::var("GITHUB_SHA")?;
    let workflow = env::var("GITHUB_WORKFLOW_SHA")?;
    ensure!(
        is_commit_id(&candidate) && candidate == workflow,
        "join source and workflow differ"
    );
    let (run, attempt) =
        native_verification_dispatch::bind_hosted(&candidate, "release_tests", &target)?;
    let root = workspace;
    let parallel = target == "all-native";
    let single_native = if parallel {
        None
    } else {
        Some(native(&target)?)
    };
    let temp = PathBuf::from(env::var_os("RUNNER_TEMP").context("join receipt custody")?)
        .canonicalize()?;
    let deadline = Deadline::after(Duration::from_secs(20));
    let git = |args: &[&str]| -> Result<String> {
        let mut command = Command::new("/usr/bin/git");
        command
            .env_clear()
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_NO_LAZY_FETCH", "1")
            .args(["--no-replace-objects", "-c", "core.fsmonitor=false"])
            .args(args)
            .current_dir(&root);
        let output = check_output_until(&mut command, "join exact Git source", deadline)?;
        ensure!(output.stderr.is_empty(), "inconclusive Git source");
        Ok(String::from_utf8(output.stdout)?)
    };
    let git_oid = |args: &[&str]| -> Result<String> {
        let output = git(args)?;
        let object = output.strip_suffix('\n').context("missing Git object")?;
        ensure!(is_commit_id(object), "ambiguous Git object");
        Ok(object.to_owned())
    };
    ensure!(
        git_oid(&["rev-parse", "--verify", "HEAD^{commit}"])? == candidate
            && git(&["rev-parse", "--show-toplevel"])?.strip_suffix('\n') == root.to_str()
            && git(&["status", "--porcelain=v1", "-z", "--untracked-files=all"])?.is_empty(),
        "join checkout is not the exact clean candidate"
    );
    let default_branch = env::var("VERIFICATION_DEFAULT_BRANCH")?;
    let default_ref = format!("refs/remotes/origin/{default_branch}^{{commit}}");
    let default = git_oid(&["rev-parse", "--verify", &default_ref])?;
    let base = git_oid(&["merge-base", "--all", &default, &candidate])?;
    let tree = git_oid(&["rev-parse", "--verify", "HEAD^{tree}"])?;
    let manifest_bytes = exact_source_file(&root, MANIFEST)?;
    let registry = serde_json::from_slice(&manifest_bytes)?;
    let manifest = digest(&manifest_bytes);
    let lock = digest(&exact_source_file(&root, "Cargo.lock")?);
    let scope = Scope {
        candidate: &candidate,
        workflow: &workflow,
        target: &target,
        base: &base,
        tree: &tree,
        manifest: &manifest,
        lock: &lock,
        run,
        attempt,
    };
    let read = |path, validate: &dyn Fn(&Value) -> bool| -> Result<Option<bool>> {
        Ok(read_receipt(&temp, path)?.as_ref().map(validate))
    };
    let mut per_target = BTreeMap::new();
    let native_status = if let Some(native) = single_native {
        let selected = component(
            &env::var("VERIFICATION_NATIVE_RESULT")?,
            native_receipt(
                &temp,
                "verification-join-native",
                native,
                &scope,
                "selected",
                &registry,
            ),
        );
        per_target.insert(target.as_str(), selected);
        selected
    } else {
        ensure!(
            env::var("VERIFICATION_NATIVE_RESULT")? == "skipped",
            "unexpected simultaneous single-target native job"
        );
        for (job, host) in RELEASE_PARALLEL_TARGETS {
            let target_scope = Scope {
                target: host,
                ..scope
            };
            let status = env::var(format!(
                "VERIFICATION_{}_RESULT",
                job.replace('-', "_").to_ascii_uppercase()
            ))?;
            let selected = component(
                &status,
                native_receipt(
                    &temp,
                    &format!("verification-join-native-{host}"),
                    native(host)?,
                    &target_scope,
                    "release-parallel",
                    &registry,
                ),
            );
            ensure!(
                per_target.insert(host, selected).is_none(),
                "duplicate parallel native host"
            );
        }
        if every_parallel_host_confirmed(&per_target) {
            "confirmed"
        } else {
            "unconfirmed_hosts"
        }
    };
    let common_upstream = env::var("VERIFICATION_COMMON_RESULT")?;
    let common_status = match single_native {
        None | Some(Native::Linux) if common_upstream == "skipped" => {
            let covered_by = if parallel { X64 } else { target.as_str() };
            if per_target.get(covered_by) == Some(&"confirmed") {
                "covered_by_selected_linux"
            } else {
                "selected_unconfirmed"
            }
        }
        None | Some(Native::Linux) => "unexpected_common_job",
        _ => component(
            &common_upstream,
            read("verification-join-common/component.json", &|row| {
                linux(row, &scope, X64, "release-common", &registry)
            }),
        ),
    };
    let proof_status = component(
        &env::var("VERIFICATION_PROOF_RESULT")?,
        read(
            "verification-join-proof/cockpit-hosted-test-proof.json",
            &|row| proof(row, &scope),
        ),
    );
    let complete = native_status == "confirmed"
        && matches!(common_status, "confirmed" | "covered_by_selected_linux")
        && proof_status == "confirmed";
    let value = json!({
        "schemaVersion":1,"kind":"release_diagnostic_component_join",
        "candidateSha":candidate,"workflowSha":workflow,"run":run,"attempt":attempt,"selectedTarget":target,
        "diagnosticComponentsComplete":complete,"formalAcceptance":false,"attributedCaseCounts":"not_observed",
        "components":{"native":native_status,"nativeByTarget":per_target,"common":common_status,"proof":proof_status},
    });
    let mut receipt = tempfile::NamedTempFile::new_in(&temp)?;
    serde_json::to_writer(&mut receipt, &value)?;
    receipt.write_all(b"\n")?;
    receipt.as_file().sync_all()?;
    receipt.persist_noclobber(temp.join("cockpit-verification-join.json"))?;
    println!("{value}");
    Ok(complete)
}

pub(super) fn run_manual(args: impl Iterator<Item = OsString>) -> i32 {
    match observe(args) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(error) => {
            eprintln!("Release diagnostic component join refused: {error:#}");
            2
        }
    }
}

#[cfg(test)]
#[path = "hosted_component_join_tests.rs"]
mod tests;
