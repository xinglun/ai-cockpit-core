use super::*;
use serde::{Deserialize, Serialize};
use std::{io::Write, time::Duration};

use super::proof_result::strict_json;
#[path = "trust_transport.rs"]
mod trust_transport;
use trust_transport::TransportPins;

pub(super) const RECEIPT: &str = "cockpit-proof-review-admission.json";
const MANIFEST_FILE: &str = "trust-manifest.json";
const EXTERNAL_VERIFIER: &str = "cockpit-projection-boundary";
const PROVENANCE_FILE: &str = "verifier-provenance.json";
const BASELINE_FILE: &str = "review-binding.json";
const COVERAGE_FILE: &str = "source-coverage.json";
const LEDGER_DIRECTORY: &str = "ledger";
const EVIDENCE_DIRECTORY: &str = "evidence";
const MANIFEST_PIN: &str = "HCI_TRUST_MANIFEST_SHA256";
const RECEIPT_PIN: &str = "HCI_REVIEW_ADMISSION_SHA256";
const PROVENANCE_KIND: &str = "external_proof_review_verifier";

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TrustManifest {
    schema_version: u32,
    verifier_sha256: String,
    verifier_source_revision: String,
    verifier_provenance_sha256: String,
    baseline_sha256: String,
    ledger_sha256: String,
    coverage_sha256: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct VerifierProvenance {
    schema_version: u32,
    kind: String,
    verifier_sha256: String,
    source_revision: String,
    target: String,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Identity {
    repository_id: String,
    source_root: String,
    source_revision: String,
    source_tree: String,
    workflow_revision: String,
    run_id: String,
    run_attempt: String,
    route: String,
    registry_sha256: String,
    gate_manifest_sha256: String,
    native_route_sha256: String,
    native_gate_receipt_sha256: String,
    native_release_join_sha256: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AdmissionReceipt {
    schema_version: u32,
    kind: String,
    state: String,
    authority_scope: String,
    identity: Identity,
    authority_transport: TransportPins,
    authority_transport_sha256: String,
    trust_manifest_sha256: String,
    trust_manifest_json: String,
    verifier_provenance_json: String,
    verifier_report_sha256: String,
    verifier_report_json: String,
}

fn sha(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

fn is_sha(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

fn environment(name: &str) -> Result<String> {
    let value = env::var(name).with_context(|| format!("missing externally supplied {name}"))?;
    ensure!(
        !value.trim().is_empty(),
        "missing externally supplied {name}"
    );
    Ok(value)
}

fn parse_json<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    strict_json::reject_duplicate_json_keys(bytes).map_err(anyhow::Error::msg)?;
    serde_json::from_slice(bytes).context("decode exact proof review admission input")
}

fn manifest(bytes: &[u8], expected: &str) -> Result<TrustManifest> {
    ensure!(
        is_sha(expected) && sha(bytes) == expected,
        "independent proof review trust manifest digest mismatch"
    );
    let trust: TrustManifest = parse_json(bytes)?;
    ensure!(
        trust.schema_version == 1
            && is_commit_id(&trust.verifier_source_revision)
            && [
                &trust.verifier_sha256,
                &trust.verifier_provenance_sha256,
                &trust.baseline_sha256,
                &trust.ledger_sha256,
                &trust.coverage_sha256
            ]
            .iter()
            .all(|value| is_sha(value)),
        "invalid independently pinned proof review trust manifest"
    );
    Ok(trust)
}

fn provenance(bytes: &[u8], trust: &TrustManifest) -> Result<()> {
    ensure!(
        sha(bytes) == trust.verifier_provenance_sha256,
        "external verifier provenance digest mismatch"
    );
    let actual: VerifierProvenance = parse_json(bytes)?;
    ensure!(
        actual.schema_version == 1
            && actual.kind == PROVENANCE_KIND
            && actual.verifier_sha256 == trust.verifier_sha256
            && actual.source_revision == trust.verifier_source_revision
            && actual.target == LINUX.host,
        "external verifier provenance does not bind the pinned executable, origin and platform"
    );
    Ok(())
}

fn check_report(bytes: &[u8], trust: &TrustManifest) -> Result<()> {
    let report: Value = parse_json(bytes)?;
    ensure!(
        report["schemaVersion"] == 1
            && report["kind"] == "proof_review_admission"
            && report["state"] == "accepted"
            && report["scope"] == "repository_rust_sources_v1"
            && report["sourceCoverageSchemaVersion"] == 3
            && report["classifiedMechanicalSourceUnitCount"]
                .as_u64()
                .is_some_and(|count| count > 0)
            && report["mechanicalUnitsProveSemanticCompleteness"] == false
            && report["classifiedGroupedSourceMemberCount"]
                .as_u64()
                .is_some_and(|count| count > 0)
            && report["classifiedGroupedOpaqueSourceMemberCount"]
                .as_u64()
                .zip(report["classifiedGroupedSourceMemberCount"].as_u64())
                .is_some_and(|(opaque, members)| opaque <= members)
            && report["reviewBindingSha256"] == trust.baseline_sha256
            && report["ledgerSha256"] == trust.ledger_sha256
            && report["sourceCoverageSha256"] == trust.coverage_sha256
            && report["acceptedObjectCount"]
                .as_u64()
                .is_some_and(|count| count > 0)
            && report["classifiedSourceCount"]
                .as_u64()
                .is_some_and(|count| count > 0)
            && report["classifiedProductionObligationCount"]
                .as_u64()
                .zip(report["classifiedSourceCount"].as_u64())
                .is_some_and(|(obligations, sources)| obligations >= sources)
            && report["trustAuthority"]
                == "externally_supplied_pins_required_not_authenticated_by_this_command",
        "external verifier did not return exact complete proof review admission"
    );
    Ok(())
}

fn git(source: &Path, args: &[&str], deadline: Deadline) -> Result<String> {
    let output = check_output_until(
        Command::new("/usr/bin/git")
            .env_clear()
            .arg("--no-replace-objects")
            .current_dir(source)
            .args(args)
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null"),
        "bind exact proof review candidate",
        deadline,
    )?;
    Ok(String::from_utf8(output.stdout)?.trim().to_string())
}

fn identity(
    source: &Path,
    revision: &str,
    route: &str,
    registry: &[u8],
    deadline: Deadline,
) -> Result<Identity> {
    ensure!(
        is_commit_id(revision) && git(source, &["rev-parse", "HEAD"], deadline)? == revision,
        "proof review admission source HEAD differs from tested revision"
    );
    let source_tree = git(source, &["rev-parse", "HEAD^{tree}"], deadline)?;
    ensure!(is_commit_id(&source_tree), "invalid tested source tree");
    git(
        source,
        &["diff", "--no-ext-diff", "--quiet", "HEAD", "--"],
        deadline,
    )?;
    git(
        source,
        &["diff", "--cached", "--no-ext-diff", "--quiet", "HEAD", "--"],
        deadline,
    )?;
    let route_path = match route {
        "quality" => "target/quality-route.json",
        "release" => "target/release-quality-route.json",
        _ => bail!("invalid proof review admission route"),
    };
    let workflow_revision = environment("GITHUB_WORKFLOW_SHA")?;
    let repository_id = environment("GITHUB_REPOSITORY_ID")?;
    let run_id = environment("GITHUB_RUN_ID")?;
    let run_attempt = environment("GITHUB_RUN_ATTEMPT")?;
    ensure!(
        is_commit_id(&workflow_revision)
            && [&repository_id, &run_id, &run_attempt]
                .iter()
                .all(|value| value.parse::<u64>().is_ok_and(|n| n > 0)),
        "invalid proof review hosted identity"
    );
    Ok(Identity {
        repository_id,
        source_root: source
            .to_str()
            .context("candidate root is not UTF-8")?
            .into(),
        source_revision: revision.into(),
        source_tree,
        workflow_revision,
        run_id,
        run_attempt,
        route: route.into(),
        registry_sha256: sha(registry),
        gate_manifest_sha256: sha(&exact_source_file(source, MANIFEST)?),
        native_route_sha256: sha(&exact_source_file(source, route_path)?),
        native_gate_receipt_sha256: sha(&exact_source_file(
            source,
            "target/repository-gates.json",
        )?),
        native_release_join_sha256: if route == "release" {
            Some(sha(&exact_source_file(
                source,
                "target/release-native-join.json",
            )?))
        } else {
            None
        },
    })
}

fn directory(root: &Path, relative: &str) -> Result<PathBuf> {
    let path = root.join(relative);
    ensure!(
        path.canonicalize()? == path && fs::symlink_metadata(&path)?.is_dir(),
        "external trust package directory is not regular or canonical: {relative}"
    );
    Ok(path)
}

fn ledger_digest(ledger: &Path) -> Result<String> {
    let mut digests = BTreeMap::new();
    for item in fs::read_dir(ledger)? {
        let entry = item?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("invalid ledger name"))?;
        ensure!(
            name.ends_with(".json"),
            "unexpected external trust ledger file"
        );
        digests.insert(name.clone(), sha(&exact_source_file(ledger, &name)?));
    }
    ensure!(!digests.is_empty(), "external trust ledger is empty");
    Ok(sha(&serde_json::to_vec(&digests)?))
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

fn verify_receipt(
    bytes: &[u8],
    receipt_pin: &str,
    manifest_pin: &str,
    transport_pin: &str,
    expected: &Identity,
) -> Result<()> {
    ensure!(
        is_sha(receipt_pin) && sha(bytes) == receipt_pin,
        "proof review admission receipt digest mismatch"
    );
    let receipt: AdmissionReceipt = parse_json(bytes)?;
    ensure!(
        receipt.schema_version == 1
            && receipt.kind == "hosted_proof_review_admission"
            && receipt.state == "accepted"
            && receipt.authority_scope
                == "externally_pinned_inputs_not_authenticated_by_candidate_workflow"
            && receipt.identity == *expected
            && receipt.trust_manifest_sha256 == manifest_pin
            && receipt.authority_transport.trust_manifest_sha256 == manifest_pin
            && is_sha(transport_pin)
            && receipt.authority_transport_sha256 == transport_pin
            && receipt.authority_transport.binding()? == transport_pin,
        "proof review admission does not bind current candidate, run, attempt and native evidence"
    );
    let trust = manifest(receipt.trust_manifest_json.as_bytes(), manifest_pin)?;
    provenance(receipt.verifier_provenance_json.as_bytes(), &trust)?;
    ensure!(
        sha(receipt.verifier_report_json.as_bytes()) == receipt.verifier_report_sha256,
        "external verifier admission report digest mismatch"
    );
    check_report(receipt.verifier_report_json.as_bytes(), &trust)
}

pub(super) fn require(
    source: &Path,
    revision: &str,
    route: &str,
    runner_temp: &Path,
    deadline: Deadline,
) -> Result<String> {
    let receipt_pin = environment(RECEIPT_PIN)?;
    let manifest_pin = environment(MANIFEST_PIN)?;
    let transport_pin = environment("HCI_EXPECTED_TRANSPORT_SHA256")?;
    let registry = serde_json::to_vec(&run::proof_review_inventory())?;
    let expected = identity(source, revision, route, &registry, deadline)?;
    let bytes = exact_source_file(runner_temp, RECEIPT)?;
    verify_receipt(
        &bytes,
        &receipt_pin,
        &manifest_pin,
        &transport_pin,
        &expected,
    )?;
    Ok(receipt_pin)
}

struct TrustPackage {
    package: PathBuf,
    transport: TransportPins,
    trust_pin: String,
    manifest_bytes: Vec<u8>,
    trust: TrustManifest,
    provenance_bytes: Vec<u8>,
    tool_bytes: Vec<u8>,
    ledger: PathBuf,
    evidence: PathBuf,
}

fn load_trust(source: &Path, deadline: Deadline) -> Result<TrustPackage> {
    let transport = TransportPins::read()?;
    let trust_pin = transport.trust_manifest_sha256.clone();
    let package = trust_transport::materialize(source, &transport, deadline)?;
    let manifest_bytes = exact_source_file(&package, MANIFEST_FILE)?;
    let trust = manifest(&manifest_bytes, &trust_pin)?;
    let provenance_bytes = exact_source_file(&package, PROVENANCE_FILE)?;
    provenance(&provenance_bytes, &trust)?;
    let tool_bytes = exact_source_file(&package, EXTERNAL_VERIFIER)?;
    ensure!(
        sha(&tool_bytes) == trust.verifier_sha256,
        "external verifier executable digest mismatch"
    );
    ensure!(
        sha(&exact_source_file(&package, BASELINE_FILE)?) == trust.baseline_sha256
            && sha(&exact_source_file(&package, COVERAGE_FILE)?) == trust.coverage_sha256,
        "external baseline or source coverage digest mismatch"
    );
    let ledger = directory(&package, LEDGER_DIRECTORY)?;
    let evidence = directory(&package, EVIDENCE_DIRECTORY)?;
    ensure!(
        ledger_digest(&ledger)? == trust.ledger_sha256,
        "external ledger digest mismatch"
    );
    ensure!(
        fs::read_dir(&evidence)?.next().is_some(),
        "external proof review evidence directory is empty"
    );
    ensure!(
        !deadline.reached(),
        "proof review trust package check exhausted its deadline"
    );
    Ok(TrustPackage {
        package,
        transport,
        trust_pin,
        manifest_bytes,
        trust,
        provenance_bytes,
        tool_bytes,
        ledger,
        evidence,
    })
}

pub(super) fn run_transport_config(
    args: impl IntoIterator<Item = std::ffi::OsString>,
) -> Result<()> {
    trust_transport::run_config(args)
}

pub(super) fn run_trust_preflight(
    args: impl IntoIterator<Item = std::ffi::OsString>,
) -> Result<()> {
    let args = args.into_iter().collect::<Vec<_>>();
    let [source] = args.as_slice() else {
        bail!("expected source directory for early proof review trust preflight");
    };
    let deadline = Deadline::after(Duration::from_secs(
        hci_formal_budget::proof_review_trust_preflight_budget().0,
    ));
    let source = Path::new(source).canonicalize()?;
    let trust = load_trust(&source, deadline)?;
    trust.transport.outputs()?;
    println!(
        "external proof review package checked: {}; final exact admission remains mandatory",
        trust.trust_pin
    );
    Ok(())
}

pub(super) fn run_manual(args: impl IntoIterator<Item = std::ffi::OsString>) -> Result<()> {
    let args = args.into_iter().collect::<Vec<_>>();
    let [source, revision, route] = args.as_slice() else {
        bail!("expected source directory, tested revision, and route for proof review admission");
    };
    let source = Path::new(source).canonicalize()?;
    let revision = revision.to_str().context("tested revision is not UTF-8")?;
    let route = route.to_str().context("route is not UTF-8")?;
    let runner_temp = PathBuf::from(environment("RUNNER_TEMP")?).canonicalize()?;
    ensure!(
        !runner_temp.starts_with(&source) && !source.starts_with(&runner_temp),
        "proof review receipt directory must be separate from source"
    );
    let deadline = Deadline::after(Duration::from_secs(
        hci_formal_budget::proof_review_admission_budget().0,
    ));
    let TrustPackage {
        package,
        transport,
        trust_pin,
        manifest_bytes,
        trust,
        provenance_bytes,
        tool_bytes,
        ledger,
        evidence,
    } = load_trust(&source, deadline)?;
    ensure!(
        !runner_temp.starts_with(&package),
        "receipt and private verifier staging must not write inside the external trust package"
    );
    let registry = serde_json::to_vec(&run::proof_review_inventory())?;
    let initial = identity(&source, revision, route, &registry, deadline)?;
    let private = tempfile::tempdir_in(&runner_temp)?;
    let registry_path = private.path().join("canonical-registry.json");
    write_new(&registry_path, &registry)?;
    let verifier = private.path().join(EXTERNAL_VERIFIER);
    write_new(&verifier, &tool_bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&verifier, fs::Permissions::from_mode(0o500))?;
    }
    ensure!(
        sha(&exact_source_file(private.path(), EXTERNAL_VERIFIER)?) == trust.verifier_sha256,
        "private external verifier differs from pinned bytes"
    );
    let report = check_output_until(
        Command::new(&verifier)
            .current_dir(private.path())
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args([
                std::ffi::OsStr::new("proof-review-admission"),
                source.as_os_str(),
                registry_path.as_os_str(),
                package.join(BASELINE_FILE).as_os_str(),
                std::ffi::OsStr::new(&trust.baseline_sha256),
                ledger.as_os_str(),
                std::ffi::OsStr::new(&trust.ledger_sha256),
                evidence.as_os_str(),
                package.join(COVERAGE_FILE).as_os_str(),
                std::ffi::OsStr::new(&trust.coverage_sha256),
            ]),
        "execute independently pinned proof review verifier",
        deadline,
    )?;
    check_report(&report.stdout, &trust)?;
    ensure!(
        sha(&exact_source_file(private.path(), EXTERNAL_VERIFIER)?) == trust.verifier_sha256
            && exact_source_file(private.path(), "canonical-registry.json")? == registry
            && identity(&source, revision, route, &registry, deadline)? == initial,
        "proof review input or verifier changed during admission"
    );
    ensure!(
        sha(&exact_source_file(&package, BASELINE_FILE)?) == trust.baseline_sha256
            && sha(&exact_source_file(&package, COVERAGE_FILE)?) == trust.coverage_sha256
            && ledger_digest(&ledger)? == trust.ledger_sha256
            && exact_source_file(&package, MANIFEST_FILE)? == manifest_bytes
            && exact_source_file(&package, PROVENANCE_FILE)? == provenance_bytes,
        "external trust package changed during admission"
    );
    let receipt = AdmissionReceipt {
        schema_version: 1,
        kind: "hosted_proof_review_admission".into(),
        state: "accepted".into(),
        authority_scope: "externally_pinned_inputs_not_authenticated_by_candidate_workflow".into(),
        identity: initial,
        authority_transport_sha256: transport.binding()?,
        authority_transport: transport,
        trust_manifest_sha256: trust_pin.clone(),
        trust_manifest_json: String::from_utf8(manifest_bytes)?,
        verifier_provenance_json: String::from_utf8(provenance_bytes)?,
        verifier_report_sha256: sha(&report.stdout),
        verifier_report_json: String::from_utf8(report.stdout)?,
    };
    let bytes = serde_json::to_vec(&receipt)?;
    let receipt_pin = sha(&bytes);
    verify_receipt(
        &bytes,
        &receipt_pin,
        &trust_pin,
        &environment("HCI_EXPECTED_TRANSPORT_SHA256")?,
        &receipt.identity,
    )?;
    ensure!(
        !deadline.reached(),
        "proof review admission deadline exhausted"
    );
    write_new(&runner_temp.join(RECEIPT), &bytes)?;
    let mut output = fs::OpenOptions::new()
        .append(true)
        .open(environment("GITHUB_OUTPUT")?)?;
    writeln!(output, "receipt_sha256={receipt_pin}")?;
    println!("proof review admission receipt: {receipt_pin}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (TrustManifest, Vec<u8>, Vec<u8>, Identity) {
        let tool = sha(b"synthetic pinned external verifier");
        let source_revision = "a".repeat(40);
        let provenance = serde_json::to_vec(&json!({"schemaVersion":1,"kind":PROVENANCE_KIND,
            "verifierSha256":tool,"sourceRevision":source_revision,"target":LINUX.host}))
        .unwrap();
        let trust = TrustManifest {
            schema_version: 1,
            verifier_sha256: tool,
            verifier_source_revision: source_revision,
            verifier_provenance_sha256: sha(&provenance),
            baseline_sha256: sha(b"baseline"),
            ledger_sha256: sha(b"ledger"),
            coverage_sha256: sha(b"coverage"),
        };
        let report = serde_json::to_vec(&json!({"schemaVersion":1,"kind":"proof_review_admission","state":"accepted",
            "scope":"repository_rust_sources_v1","sourceCoverageSchemaVersion":3,"reviewBindingSha256":trust.baseline_sha256,
            "ledgerSha256":trust.ledger_sha256,"sourceCoverageSha256":trust.coverage_sha256,
            "acceptedObjectCount":2,"classifiedSourceCount":3,"classifiedProductionObligationCount":4,"classifiedMechanicalSourceUnitCount":5,"mechanicalUnitsProveSemanticCompleteness":false,"classifiedGroupedSourceMemberCount":6,"classifiedGroupedOpaqueSourceMemberCount":4,
            "trustAuthority":"externally_supplied_pins_required_not_authenticated_by_this_command"})).unwrap();
        let identity = Identity {
            repository_id: "1".into(),
            source_root: "/synthetic/candidate".into(),
            source_revision: "b".repeat(40),
            source_tree: "c".repeat(40),
            workflow_revision: "d".repeat(40),
            run_id: "2".into(),
            run_attempt: "1".into(),
            route: "release".into(),
            registry_sha256: sha(b"registry"),
            gate_manifest_sha256: sha(b"gates"),
            native_route_sha256: sha(b"route"),
            native_gate_receipt_sha256: sha(b"native"),
            native_release_join_sha256: Some(sha(b"join")),
        };
        (trust, provenance, report, identity)
    }

    #[test]
    fn trust_and_admission_receipt_reject_wrong_pins_stale_attempt_and_false_success() {
        let (trust, provenance_bytes, report, identity) = fixture();
        let manifest_bytes = serde_json::to_vec(&trust).unwrap();
        let pin = sha(&manifest_bytes);
        assert!(manifest(&manifest_bytes, "").is_err());
        assert!(manifest(&manifest_bytes, &sha(b"wrong")).is_err());
        assert!(manifest(&manifest_bytes, &pin).is_ok());
        assert!(provenance(&provenance_bytes, &trust).is_ok());
        assert!(provenance(b"wrong provenance", &trust).is_err());
        assert!(check_report(&report, &trust).is_ok());
        let mut missing_units: Value = serde_json::from_slice(&report).unwrap();
        missing_units
            .as_object_mut()
            .unwrap()
            .remove("classifiedMechanicalSourceUnitCount");
        assert!(
            check_report(&serde_json::to_vec(&missing_units).unwrap(), &trust).is_err(),
            "mechanical source unit coverage must not be omitted"
        );
        assert!(check_report(b"{\"state\":\"accepted\"}", &trust).is_err());
        let mut overstated: Value = serde_json::from_slice(&report).unwrap();
        overstated["mechanicalUnitsProveSemanticCompleteness"] = json!(true);
        assert!(check_report(&serde_json::to_vec(&overstated).unwrap(), &trust).is_err());
        let mut grouped: Value = serde_json::from_slice(&report).unwrap();
        grouped["classifiedGroupedOpaqueSourceMemberCount"] = json!(7);
        assert!(check_report(&serde_json::to_vec(&grouped).unwrap(), &trust).is_err());
        grouped["classifiedGroupedSourceMemberCount"] = json!(0);
        assert!(check_report(&serde_json::to_vec(&grouped).unwrap(), &trust).is_err());
        let transport: TransportPins = serde_json::from_value(json!({"authorityRepository":"external-authority/reviews",
            "authorityRunId":"15","authorityArtifactId":"42","authorityArchiveSha256":sha(b"fixture ZIP"),"trustManifestSha256":pin})).unwrap();
        let transport_pin = transport.binding().unwrap();
        let mut receipt = AdmissionReceipt {
            schema_version: 1,
            kind: "hosted_proof_review_admission".into(),
            state: "accepted".into(),
            authority_scope: "externally_pinned_inputs_not_authenticated_by_candidate_workflow"
                .into(),
            identity: serde_json::from_value(serde_json::to_value(&identity).unwrap()).unwrap(),
            authority_transport: transport,
            authority_transport_sha256: transport_pin.clone(),
            trust_manifest_sha256: pin.clone(),
            trust_manifest_json: String::from_utf8(manifest_bytes).unwrap(),
            verifier_provenance_json: String::from_utf8(provenance_bytes).unwrap(),
            verifier_report_sha256: sha(&report),
            verifier_report_json: String::from_utf8(report).unwrap(),
        };
        let bytes = serde_json::to_vec(&receipt).unwrap();
        assert!(verify_receipt(&bytes, &sha(&bytes), &pin, &transport_pin, &identity).is_ok());
        assert!(verify_receipt(&bytes, &sha(b"wrong"), &pin, &transport_pin, &identity).is_err());
        assert!(
            verify_receipt(
                &bytes,
                &sha(&bytes),
                &pin,
                &sha(b"wrong transport"),
                &identity
            )
            .is_err()
        );
        receipt.identity.source_root = "/synthetic/other-checkout".into();
        let bytes = serde_json::to_vec(&receipt).unwrap();
        assert!(verify_receipt(&bytes, &sha(&bytes), &pin, &transport_pin, &identity).is_err());
        receipt.identity.source_root = identity.source_root.clone();
        receipt.identity.run_attempt = "2".into();
        let bytes = serde_json::to_vec(&receipt).unwrap();
        assert!(verify_receipt(&bytes, &sha(&bytes), &pin, &transport_pin, &identity).is_err());
    }
}
