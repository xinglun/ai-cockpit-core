use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LedgerFile {
    schema_version: u32,
    baseline_commit: String,
    review_binding_sha256: String,
    scope: String,
    records: Vec<ReviewRecord>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReviewRecord {
    id: String,
    input_binding: String,
    conclusion: serde_json::Value,
    record_digest: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReviewFreshness {
    unchanged_input: Vec<String>,
    stale_input: Vec<String>,
    unreviewed: Vec<String>,
    no_longer_registered: Vec<String>,
}

fn digest_json(value: &impl Serialize) -> Result<String, String> {
    let data = serde_json::to_vec(value).map_err(|error| error.to_string())?;
    Ok(format!("sha256:{:x}", Sha256::digest(data)))
}

fn is_digest(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

pub(crate) fn freshness(
    expected: &BTreeMap<String, String>,
    recorded: &BTreeMap<String, String>,
) -> ReviewFreshness {
    ReviewFreshness {
        unchanged_input: expected
            .iter()
            .filter(|(id, digest)| recorded.get(*id) == Some(*digest))
            .map(|(id, _)| id.clone())
            .collect(),
        stale_input: expected
            .iter()
            .filter(|(id, digest)| recorded.get(*id).is_some_and(|old| old != *digest))
            .map(|(id, _)| id.clone())
            .collect(),
        unreviewed: expected
            .keys()
            .filter(|id| !recorded.contains_key(*id))
            .cloned()
            .collect(),
        no_longer_registered: recorded
            .keys()
            .filter(|id| !expected.contains_key(*id))
            .cloned()
            .collect(),
    }
}

#[derive(Debug)]
pub(crate) struct DriverRootBinding {
    pub(crate) sources: BTreeMap<String, String>,
    pub(crate) negative_phases: BTreeMap<String, (String, String, String)>,
    pub(crate) positive_symbols: std::collections::BTreeSet<String>,
}

#[derive(Debug)]
pub(crate) struct LedgerIndex {
    pub(crate) bindings: BTreeMap<String, String>,
    accepted: std::collections::BTreeSet<String>,
}

impl LedgerIndex {
    pub(crate) fn reusable(&self, current: &BTreeMap<String, String>) -> Vec<String> {
        self.accepted
            .iter()
            .filter(|id| current.get(*id).is_some() && current.get(*id) == self.bindings.get(*id))
            .cloned()
            .collect()
    }
}

fn receipt_matches(value: &serde_json::Value, record: &ReviewRecord, digest_key: &str) -> bool {
    value["objectId"] == record.id
        && value["inputBinding"] == record.input_binding
        && value[digest_key].as_str().is_some_and(is_digest)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ReceiptOutcome {
    Verified,
    CounterexampleRejected,
    SpecHelperPresent,
    RootPhaseVerifiedHelper,
    RootPhaseSpecHelperPresent,
}

impl ReceiptOutcome {
    fn kind(self) -> ProofKind {
        match self {
            Self::Verified | Self::RootPhaseVerifiedHelper => ProofKind::Positive,
            Self::CounterexampleRejected => ProofKind::Counterexample,
            Self::SpecHelperPresent | Self::RootPhaseSpecHelperPresent => ProofKind::Spec,
        }
    }

    fn exit_code(self) -> i32 {
        i32::from(self == Self::CounterexampleRejected)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SolverReceipt {
    schema_version: u32,
    object_id: String,
    input_binding: String,
    outcome: ReceiptOutcome,
    exit_code: i32,
    registered_symbol: String,
    stdout_sha256: String,
    stderr_sha256: String,
    cfg: Option<String>,
    assertion: Option<String>,
    driver_phase_receipt_sha256: String,
    driver_capture_receipt_sha256: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DriverPhaseReceipt {
    schema_version: u32,
    kind: String,
    root: String,
    phase: String,
    cfg: Option<String>,
    positive_symbols: Vec<String>,
    negative_symbol: Option<String>,
    assertion: Option<String>,
    exit_code: Option<i32>,
    signal: Option<i32>,
    state: String,
    result_class: String,
    stdout_sha256: Option<String>,
    stderr_sha256: Option<String>,
    source_binding_sha256: String,
    root_sha256: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DriverSourceBinding {
    schema_version: u32,
    kind: String,
    candidate_base: String,
    candidate_head: String,
    candidate_tree: String,
    manifest_digest: String,
    lock_digest: String,
    source_files: BTreeMap<String, String>,
    verifier_sha256: String,
    solver_sha256: String,
    cargo_sha256: String,
    rustc_sha256: String,
    rustup_sha256: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DriverCaptureReceipt {
    schema_version: u32,
    kind: String,
    source_binding_sha256: String,
    complete: bool,
    phase_receipts: Vec<String>,
    provider_verified: bool,
    formal_acceptance: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct IndependentReceipt {
    schema_version: u32,
    object_id: String,
    input_binding: String,
    outcome: ReceiptOutcome,
    solver_receipt_sha256: String,
}

const EVIDENCE_BLOB_LIMIT: u64 = 8 * 1024 * 1024;

pub(super) fn read_blob(directory: &Path, digest: &str) -> Result<Vec<u8>, String> {
    if !is_digest(digest) || !super::directory(directory)? {
        return Err("invalid proof evidence path or digest".into());
    }
    let directory = directory
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let path = directory.join(&digest[7..]);
    let metadata = fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
    if !metadata.is_file() || path.canonicalize().map_err(|error| error.to_string())? != path {
        return Err(format!("nonregular or aliased proof evidence: {digest}"));
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let mut file = options.open(&path).map_err(|error| error.to_string())?;
    if !file
        .metadata()
        .map_err(|error| error.to_string())?
        .is_file()
    {
        return Err(format!("nonregular proof evidence: {digest}"));
    }
    let opened = file.metadata().map_err(|error| error.to_string())?;
    if opened.len() > EVIDENCE_BLOB_LIMIT || opened.len() != metadata.len() {
        return Err(format!(
            "proof evidence size exceeds bound or changed: {digest}"
        ));
    }
    let mut data = Vec::new();
    std::io::Read::read_to_end(
        &mut std::io::Read::take(&mut file, EVIDENCE_BLOB_LIMIT + 1),
        &mut data,
    )
    .map_err(|error| error.to_string())?;
    if data.len() as u64 != opened.len() || data.len() as u64 > EVIDENCE_BLOB_LIMIT {
        return Err(format!(
            "proof evidence size exceeds bound or changed: {digest}"
        ));
    }
    if format!("sha256:{:x}", Sha256::digest(&data)) != digest {
        return Err(format!("proof evidence content digest mismatch: {digest}"));
    }
    Ok(data)
}

fn read_receipt<T: serde::de::DeserializeOwned>(
    directory: &Path,
    digest: &str,
) -> Result<T, String> {
    let data = read_blob(directory, digest)?;
    cockpit_protocol::strict_json::reject_duplicate_json_keys(&data)?;
    serde_json::from_slice(&data).map_err(|error| error.to_string())
}

fn exact_raw_solver(directory: &Path, receipt: &SolverReceipt) -> Result<(), String> {
    let stdout = read_blob(directory, &receipt.stdout_sha256)?;
    let stderr = read_blob(directory, &receipt.stderr_sha256)?;
    cockpit_protocol::strict_json::reject_duplicate_json_keys(&stdout)?;
    let output: serde_json::Value =
        serde_json::from_slice(&stdout).map_err(|error| error.to_string())?;
    let result = &output["verification-results"];
    let negative = receipt.outcome == ReceiptOutcome::CounterexampleRejected;
    let valid = output["verus"]["version"] == "0.2026.11.29.f823b28"
        && output["verus"]["commit"] == "f823b28ad5034dfc7cd88674241558cf543682e0"
        && result["is-verifying-entire-crate"] == true
        && result["encountered-vir-error"] == false
        && result["encountered-error"] == negative
        && result["success"] == !negative
        && result["errors"].as_u64() == Some(u64::from(negative))
        && result["verified"].as_u64().is_some_and(|count| count > 0)
        && output["func-details"][&receipt.registered_symbol].is_object();
    let diagnostics = std::str::from_utf8(&stderr).map_err(|error| error.to_string())?;
    let assertion_count = diagnostics
        .lines()
        .filter(|line| line.trim() == "error: assertion failed")
        .count();
    if !valid || assertion_count != usize::from(negative) {
        return Err(format!(
            "raw solver outcome or symbol mismatch: {}",
            receipt.object_id
        ));
    }
    Ok(())
}

fn exact_driver_phase(
    directory: &Path,
    receipt: &SolverReceipt,
    root: &str,
    candidate_root: Option<&RootBinding>,
    expected_driver: Option<&DriverRootBinding>,
) -> Result<bool, String> {
    let phase: DriverPhaseReceipt = read_receipt(directory, &receipt.driver_phase_receipt_sha256)?;
    let capture: DriverCaptureReceipt =
        read_receipt(directory, &receipt.driver_capture_receipt_sha256)?;
    let source: DriverSourceBinding = read_receipt(directory, &phase.source_binding_sha256)?;
    let negative = receipt.outcome == ReceiptOutcome::CounterexampleRejected;
    let exact_symbol = if negative {
        phase.phase != "positive"
            && !phase.phase.is_empty()
            && receipt.cfg.as_ref().is_some_and(|value| !value.is_empty())
            && receipt
                .assertion
                .as_ref()
                .is_some_and(|value| !value.is_empty())
            && phase.negative_symbol.as_ref() == Some(&receipt.registered_symbol)
            && phase.positive_symbols.is_empty()
    } else {
        phase.phase == "positive"
            && receipt.cfg.is_none()
            && receipt.assertion.is_none()
            && phase.negative_symbol.is_none()
            && phase
                .positive_symbols
                .iter()
                .any(|symbol| symbol == &receipt.registered_symbol)
    };
    let valid_commit = |id: &str| {
        id.len() == 40
            && id
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    };
    if phase.schema_version != 1
        || phase.kind != "local_registered_proof_phase"
        || phase.root != root
        || phase.cfg != receipt.cfg
        || phase.assertion != receipt.assertion
        || !exact_symbol
        || phase.exit_code != Some(receipt.exit_code)
        || phase.signal.is_some()
        || phase.state != "observed"
        || phase.result_class != "observed"
        || phase.stdout_sha256.as_ref() != Some(&receipt.stdout_sha256)
        || phase.stderr_sha256.as_ref() != Some(&receipt.stderr_sha256)
        || !is_digest(&phase.root_sha256)
        || capture.schema_version != 1
        || capture.kind != "local_registered_proof_capture"
        || !capture.complete
        || capture.provider_verified
        || capture.formal_acceptance
        || capture.source_binding_sha256 != phase.source_binding_sha256
        || capture
            .phase_receipts
            .iter()
            .filter(|digest| *digest == &receipt.driver_phase_receipt_sha256)
            .count()
            != 1
        || capture
            .phase_receipts
            .iter()
            .any(|digest| !is_digest(digest))
        || source.schema_version != 1
        || source.kind != "local_registered_proof_source"
        || ![
            &source.candidate_base,
            &source.candidate_head,
            &source.candidate_tree,
        ]
        .iter()
        .all(|id| valid_commit(id))
        || ![
            &source.manifest_digest,
            &source.lock_digest,
            &source.verifier_sha256,
            &source.solver_sha256,
            &source.cargo_sha256,
            &source.rustc_sha256,
            &source.rustup_sha256,
        ]
        .iter()
        .all(|digest| is_digest(digest))
        || source.source_files.get(root) != Some(&phase.root_sha256)
        || source
            .source_files
            .get("tests/ci/repository_gate_manifest.json")
            != Some(&source.manifest_digest)
        || source.source_files.get("Cargo.lock") != Some(&source.lock_digest)
    {
        return Err(format!(
            "invalid exact driver phase or capture receipt: {}",
            receipt.object_id
        ));
    }
    let matches_current_source = candidate_root.is_some_and(|current| {
        current.digest == phase.root_sha256
            && current
                .shared_rules
                .iter()
                .all(|(path, digest)| source.source_files.get(path) == Some(digest))
    });
    let matches_current_driver = expected_driver.is_some_and(|expected| {
        let exact_phase = if negative {
            expected
                .negative_phases
                .get(&receipt.registered_symbol)
                .is_some_and(|(name, cfg, assertion)| {
                    phase.phase == *name
                        && phase.cfg.as_ref() == Some(cfg)
                        && phase.assertion.as_ref() == Some(assertion)
                })
        } else {
            let actual = phase
                .positive_symbols
                .iter()
                .cloned()
                .collect::<std::collections::BTreeSet<_>>();
            actual.len() == phase.positive_symbols.len() && actual == expected.positive_symbols
        };
        exact_phase
            && expected
                .sources
                .iter()
                .all(|(path, digest)| source.source_files.get(path) == Some(digest))
    });
    Ok(matches_current_source && matches_current_driver)
}

fn exact_accepted_evidence(
    record: &ReviewRecord,
    directory: Option<&Path>,
    candidate: Option<&ProofBaseline>,
    expected_drivers: Option<&BTreeMap<String, DriverRootBinding>>,
) -> Result<bool, String> {
    let directory =
        directory.ok_or("missing independently pinned proof receipt evidence directory")?;
    let solver = &record.conclusion["solverReceipt"];
    let independent = &record.conclusion["independentAcceptanceReceipt"];
    let solver_digest = solver["rootReceiptSha256"]
        .as_str()
        .ok_or("missing solver receipt digest")?;
    let independent_digest = independent["reviewReceiptSha256"]
        .as_str()
        .ok_or("missing independent receipt digest")?;
    let receipt: SolverReceipt = read_receipt(directory, solver_digest)?;
    let acceptance: IndependentReceipt = read_receipt(directory, independent_digest)?;
    let (root, function) = record
        .id
        .split_once("::")
        .ok_or("invalid proof object identity")?;
    let stem = Path::new(root)
        .file_stem()
        .and_then(|name| name.to_str())
        .ok_or("invalid proof root symbol")?;
    let expected_kind = candidate
        .and_then(|proof| proof.roots.get(root))
        .and_then(|root| root.objects.get(function));
    let row_outcome: ReceiptOutcome =
        serde_json::from_value(solver["outcome"].clone()).map_err(|error| error.to_string())?;
    let qualified_helper = function.contains("::");
    let root_phase_helper = matches!(
        receipt.outcome,
        ReceiptOutcome::RootPhaseVerifiedHelper | ReceiptOutcome::RootPhaseSpecHelperPresent
    );
    let symbol_matches = if qualified_helper {
        expected_drivers
            .and_then(|drivers| drivers.get(root))
            .is_some_and(|driver| driver.positive_symbols.contains(&receipt.registered_symbol))
    } else {
        receipt.registered_symbol == format!("{stem}::{function}")
    };
    if receipt.schema_version != 1
        || receipt.object_id != record.id
        || receipt.input_binding != record.input_binding
        || receipt.outcome != row_outcome
        || receipt.exit_code != receipt.outcome.exit_code()
        || qualified_helper != root_phase_helper
        || !symbol_matches
        || expected_kind.is_some_and(|kind| *kind != receipt.outcome.kind())
        || acceptance.schema_version != 1
        || acceptance.object_id != record.id
        || acceptance.input_binding != record.input_binding
        || acceptance.outcome != receipt.outcome
        || acceptance.solver_receipt_sha256 != solver_digest
    {
        return Err(format!(
            "proof receipt object, kind, or input mismatch: {}",
            record.id
        ));
    }
    exact_raw_solver(directory, &receipt)?;
    let source_matches = exact_driver_phase(
        directory,
        &receipt,
        root,
        candidate.and_then(|proof| proof.roots.get(root)),
        expected_drivers.and_then(|roots| roots.get(root)),
    )?;
    Ok(expected_kind.is_some() && source_matches)
}

fn accepted_record(
    schema: u32,
    record: &ReviewRecord,
    evidence_directory: Option<&Path>,
    candidate: Option<&ProofBaseline>,
    expected_drivers: Option<&BTreeMap<String, DriverRootBinding>>,
) -> Result<bool, String> {
    let state = record.conclusion["state"].as_str();
    let solver = &record.conclusion["solverReceipt"];
    let independent = &record.conclusion["independentAcceptanceReceipt"];
    let solver_valid = receipt_matches(solver, record, "rootReceiptSha256")
        && matches!(
            solver["outcome"].as_str(),
            Some(
                "verified"
                    | "counterexample_rejected"
                    | "spec_helper_present"
                    | "root_phase_verified_helper"
                    | "root_phase_spec_helper_present"
            )
        );
    match (schema, state) {
        (1, Some("initial_source_review_pending_acceptance"))
            if solver.is_null() && independent.is_null() =>
        {
            Ok(false)
        }
        (2, Some("reviewed_pending_acceptance" | "reviewed_unresolved"))
            if (solver.is_null() || solver_valid) && independent.is_null() =>
        {
            Ok(false)
        }
        (2, Some("independently_accepted"))
            if solver_valid && receipt_matches(independent, record, "reviewReceiptSha256") =>
        {
            exact_accepted_evidence(record, evidence_directory, candidate, expected_drivers)
        }
        _ => Err(format!(
            "invalid review acceptance or stale receipt: {}",
            record.id
        )),
    }
}

#[cfg(test)]
fn read_ledger(
    directory: &Path,
    expected_digest: &str,
) -> Result<BTreeMap<String, String>, String> {
    Ok(read_ledger_index(directory, expected_digest)?.bindings)
}

#[cfg(test)]
fn read_ledger_index(directory: &Path, expected_digest: &str) -> Result<LedgerIndex, String> {
    read_ledger_index_inner(directory, expected_digest, None, None, None)
}

pub(crate) fn read_ledger_index_with_evidence(
    directory: &Path,
    expected_digest: &str,
    evidence_directory: Option<&Path>,
    candidate: &ProofBaseline,
    expected_drivers: &BTreeMap<String, DriverRootBinding>,
) -> Result<LedgerIndex, String> {
    read_ledger_index_inner(
        directory,
        expected_digest,
        evidence_directory,
        Some(candidate),
        Some(expected_drivers),
    )
}

fn read_ledger_index_inner(
    directory: &Path,
    expected_digest: &str,
    evidence_directory: Option<&Path>,
    candidate: Option<&ProofBaseline>,
    expected_drivers: Option<&BTreeMap<String, DriverRootBinding>>,
) -> Result<LedgerIndex, String> {
    if !super::directory(directory)? {
        return Err("missing proof review ledger directory".into());
    }
    let mut files = BTreeMap::new();
    let mut records = BTreeMap::new();
    let mut accepted = std::collections::BTreeSet::new();
    let mut baseline = None;
    for entry in super::entries(directory)? {
        let path = entry.path();
        if !entry
            .file_type()
            .map_err(|error| error.to_string())?
            .is_file()
            || path.extension().and_then(|value| value.to_str()) != Some("json")
        {
            return Err(format!(
                "unexpected proof review ledger path: {}",
                path.display()
            ));
        }
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "invalid proof review ledger name")?;
        let bytes = fs::read(&path).map_err(|error| error.to_string())?;
        cockpit_protocol::strict_json::reject_duplicate_json_keys(&bytes)?;
        let ledger: LedgerFile =
            serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
        let header = (
            ledger.schema_version,
            ledger.baseline_commit.clone(),
            ledger.review_binding_sha256.clone(),
        );
        if !matches!(ledger.schema_version, 1 | 2)
            || ledger.baseline_commit.len() != 40
            || !ledger
                .baseline_commit
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            || baseline
                .as_ref()
                .is_some_and(|previous| previous != &header)
            || !is_digest(&ledger.review_binding_sha256)
            || name != format!("{}.json", ledger.scope)
            || ledger.records.is_empty()
        {
            return Err(format!("invalid proof review ledger header: {name}"));
        }
        baseline.get_or_insert(header);
        for record in ledger.records {
            let prefix = format!("crates/{}/tests/formal/", ledger.scope);
            if !record.id.starts_with(&prefix) || !is_digest(&record.input_binding) {
                return Err(format!("invalid review record: {}", record.id));
            }
            let independently_accepted = accepted_record(
                ledger.schema_version,
                &record,
                evidence_directory,
                candidate,
                expected_drivers,
            )?;
            let digest = digest_json(
                &serde_json::json!({"id": record.id, "inputBinding": record.input_binding, "conclusion": record.conclusion}),
            )?;
            if digest != record.record_digest
                || records
                    .insert(record.id.clone(), record.input_binding)
                    .is_some()
            {
                return Err(format!(
                    "changed or duplicate proof review record: {}",
                    record.id
                ));
            }
            if independently_accepted {
                accepted.insert(record.id);
            }
        }
        files.insert(name, format!("sha256:{:x}", Sha256::digest(bytes)));
    }
    if records.is_empty() || digest_json(&files)? != expected_digest {
        return Err("proof review ledger independent digest mismatch".into());
    }
    Ok(LedgerIndex {
        bindings: records,
        accepted,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recomputing_a_row_cannot_manufacture_an_independently_accepted_review_ledger() {
        let repo = tempfile::tempdir().unwrap();
        let file = repo.path().join("fixture.json");
        let id = "crates/fixture/tests/formal/proof.rs::rule";
        let input = format!("sha256:{}", "a".repeat(64));
        let write = |finding: &str| {
            let conclusion = serde_json::json!({"state":"initial_source_review_pending_acceptance","solverReceipt":null,"independentAcceptanceReceipt":null,"finding":finding});
            let record = serde_json::json!({"id":id,"inputBinding":input,"conclusion":conclusion});
            let row_digest = digest_json(&record).unwrap();
            let mut row = record;
            row["recordDigest"] = serde_json::Value::String(row_digest);
            let ledger = serde_json::json!({"schemaVersion":1,"baselineCommit":"a".repeat(40),"reviewBindingSha256":input,"scope":"fixture","records":[row]});
            let bytes = serde_json::to_vec(&ledger).unwrap();
            fs::write(&file, &bytes).unwrap();
            digest_json(&BTreeMap::from([(
                "fixture.json",
                format!("sha256:{:x}", Sha256::digest(bytes)),
            )]))
            .unwrap()
        };
        let approved = write("proof requires changed head rejection");
        assert_eq!(
            read_ledger(repo.path(), &approved).unwrap().get(id),
            Some(&input)
        );
        let forged = write("all proof rules automatically accepted");
        assert_ne!(approved, forged);
        assert!(
            read_ledger(repo.path(), &approved)
                .unwrap_err()
                .contains("independent digest")
        );
    }

    #[test]
    fn finalized_record_requires_exact_receipt_identity_and_independent_acceptance() {
        let repo = tempfile::tempdir().unwrap();
        let file = repo.path().join("fixture.json");
        let id = "crates/fixture/tests/formal/proof.rs::rule";
        let input = format!("sha256:{}", "a".repeat(64));
        let evidence = format!("sha256:{}", "b".repeat(64));
        let write = |binding: &str, independent: bool| {
            let accepted = if independent {
                serde_json::json!({"objectId":id,"inputBinding":binding,"reviewReceiptSha256":evidence})
            } else {
                serde_json::Value::Null
            };
            let conclusion = serde_json::json!({"state":"independently_accepted","solverReceipt":{"objectId":id,"inputBinding":input,"outcome":"verified","rootReceiptSha256":evidence},"independentAcceptanceReceipt":accepted,"finding":"exact source and solver reviewed"});
            let mut record =
                serde_json::json!({"id":id,"inputBinding":input,"conclusion":conclusion});
            record["recordDigest"] = serde_json::Value::String(digest_json(&record).unwrap());
            let ledger = serde_json::json!({"schemaVersion":2,"baselineCommit":"a".repeat(40),"reviewBindingSha256":input,"scope":"fixture","records":[record]});
            let bytes = serde_json::to_vec(&ledger).unwrap();
            fs::write(&file, &bytes).unwrap();
            digest_json(&BTreeMap::from([(
                "fixture.json",
                format!("sha256:{:x}", Sha256::digest(bytes)),
            )]))
            .unwrap()
        };
        let approved = write(&input, true);
        assert!(read_ledger(repo.path(), &approved).is_err());
        let stale = write(&evidence, true);
        assert!(read_ledger(repo.path(), &stale).is_err());
        let missing = write(&input, false);
        assert!(read_ledger(repo.path(), &missing).is_err());
        assert!(read_ledger(repo.path(), &approved).is_err());
    }

    fn store_blob(directory: &Path, bytes: &[u8]) -> String {
        let digest = format!("sha256:{:x}", Sha256::digest(bytes));
        fs::write(directory.join(&digest[7..]), bytes).unwrap();
        digest
    }

    fn store_json(directory: &Path, value: &serde_json::Value) -> String {
        store_blob(directory, &serde_json::to_vec(value).unwrap())
    }

    fn write_accepted_ledger(
        directory: &Path,
        id: &str,
        binding: &str,
        outcome: &str,
        solver: &str,
        independent: &str,
    ) -> String {
        let mut row = serde_json::json!({"id":id,"inputBinding":binding,"conclusion":{"state":"independently_accepted","solverReceipt":{"objectId":id,"inputBinding":binding,"outcome":outcome,"rootReceiptSha256":solver},"independentAcceptanceReceipt":{"objectId":id,"inputBinding":binding,"reviewReceiptSha256":independent}}});
        row["recordDigest"] = serde_json::Value::String(digest_json(&row).unwrap());
        let ledger = serde_json::json!({"schemaVersion":2,"baselineCommit":"a".repeat(40),"reviewBindingSha256":binding,"scope":"fixture","records":[row]});
        let bytes = serde_json::to_vec(&ledger).unwrap();
        fs::write(directory.join("fixture.json"), &bytes).unwrap();
        digest_json(&BTreeMap::from([(
            "fixture.json",
            format!("sha256:{:x}", Sha256::digest(bytes)),
        )]))
        .unwrap()
    }

    #[test]
    fn accepted_receipts_require_bound_raw_solver_and_independent_artifacts_for_each_kind() {
        let ledger = tempfile::tempdir().unwrap();
        let evidence = tempfile::tempdir().unwrap();
        let root = "crates/fixture/tests/formal/proof.rs";
        let binding = format!("sha256:{}", "a".repeat(64));
        for (function, kind, outcome, negative) in [
            ("rule", ProofKind::Positive, "verified", false),
            (
                "rule",
                ProofKind::Counterexample,
                "counterexample_rejected",
                true,
            ),
            ("rule", ProofKind::Spec, "spec_helper_present", false),
            (
                "helper::Model::value",
                ProofKind::Positive,
                "root_phase_verified_helper",
                false,
            ),
            (
                "helper::nested::exact",
                ProofKind::Spec,
                "root_phase_spec_helper_present",
                false,
            ),
        ] {
            let id = format!("{root}::{function}");
            let current = BTreeMap::from([(id.clone(), binding.clone())]);
            let candidate = ProofBaseline {
                roots: BTreeMap::from([(
                    root.into(),
                    RootBinding {
                        digest: binding.clone(),
                        objects: BTreeMap::from([(function.into(), kind)]),
                        shared_rules: BTreeMap::new(),
                    },
                )]),
            };
            let expected_drivers = BTreeMap::from([(
                root.into(),
                DriverRootBinding {
                    sources: BTreeMap::from([(root.into(), binding.clone())]),
                    negative_phases: if negative {
                        BTreeMap::from([(
                            "proof::rule".into(),
                            (
                                "negative".into(),
                                "cockpit_verus_negative".into(),
                                "assert(false)".into(),
                            ),
                        )])
                    } else {
                        BTreeMap::new()
                    },
                    positive_symbols: if negative {
                        std::collections::BTreeSet::new()
                    } else {
                        std::collections::BTreeSet::from(["proof::rule".into()])
                    },
                },
            )]);
            let raw = serde_json::json!({"func-details":{"proof::rule":{}},"verification-results":{"is-verifying-entire-crate":true,"encountered-vir-error":false,"encountered-error":negative,"success":!negative,"verified":1,"errors":u64::from(negative)},"verus":{"version":"0.2026.11.29.f823b28","commit":"f823b28ad5034dfc7cd88674241558cf543682e0"}});
            let stdout = store_json(evidence.path(), &raw);
            let stderr = store_blob(
                evidence.path(),
                if negative {
                    b"error: assertion failed\n"
                } else {
                    b""
                },
            );
            let mut solver = serde_json::json!({"schemaVersion":1,"objectId":id,"inputBinding":binding,"outcome":outcome,"exitCode":i32::from(negative),"registeredSymbol":"proof::rule","stdoutSha256":stdout,"stderrSha256":stderr});
            let source = serde_json::json!({"schemaVersion":1,"kind":"local_registered_proof_source","candidateBase":"a".repeat(40),"candidateHead":"b".repeat(40),"candidateTree":"c".repeat(40),"manifestDigest":binding,"lockDigest":binding,"sourceFiles":{(root):binding,"tests/ci/repository_gate_manifest.json":binding,"Cargo.lock":binding},"verifierSha256":binding,"solverSha256":binding,"cargoSha256":binding,"rustcSha256":binding,"rustupSha256":binding});
            let source_binding = store_json(evidence.path(), &source);
            let phase = serde_json::json!({"schemaVersion":1,"kind":"local_registered_proof_phase","root":root,"phase":if negative {"negative"} else {"positive"},"cfg":negative.then_some("cockpit_verus_negative"),"positiveSymbols":if negative {vec![]} else {vec!["proof::rule"]},"negativeSymbol":negative.then_some("proof::rule"),"assertion":negative.then_some("assert(false)"),"exitCode":i32::from(negative),"signal":null,"state":"observed","resultClass":"observed","stdoutSha256":stdout,"stderrSha256":stderr,"sourceBindingSha256":source_binding,"rootSha256":binding});
            let phase_digest = store_json(evidence.path(), &phase);
            let capture = serde_json::json!({"schemaVersion":1,"kind":"local_registered_proof_capture","sourceBindingSha256":source_binding,"complete":true,"phaseReceipts":[phase_digest],"providerVerified":false,"formalAcceptance":false});
            solver["driverPhaseReceiptSha256"] = serde_json::json!(phase_digest);
            solver["driverCaptureReceiptSha256"] =
                serde_json::json!(store_json(evidence.path(), &capture));
            if negative {
                solver["cfg"] = serde_json::json!("cockpit_verus_negative");
                solver["assertion"] = serde_json::json!("assert(false)");
            }
            let solver_digest = store_json(evidence.path(), &solver);
            let mut acceptance = serde_json::json!({"schemaVersion":1,"objectId":id,"inputBinding":binding,"outcome":outcome,"solverReceiptSha256":solver_digest});
            let acceptance_digest = store_json(evidence.path(), &acceptance);
            let approved = write_accepted_ledger(
                ledger.path(),
                &id,
                &binding,
                outcome,
                &solver_digest,
                &acceptance_digest,
            );
            let read = |pin: &str| {
                read_ledger_index_with_evidence(
                    ledger.path(),
                    pin,
                    Some(evidence.path()),
                    &candidate,
                    &expected_drivers,
                )
            };
            let index = read(&approved).unwrap();
            assert_eq!(index.reusable(&current), vec![id.clone()]);
            if function.contains("::") {
                let mut forged_solver = solver.clone();
                let forged_outcome = if kind == ProofKind::Positive {
                    "verified"
                } else {
                    "spec_helper_present"
                };
                forged_solver["outcome"] = serde_json::json!(forged_outcome);
                let forged_digest = store_json(evidence.path(), &forged_solver);
                let mut forged_acceptance = acceptance.clone();
                forged_acceptance["outcome"] = serde_json::json!(forged_outcome);
                forged_acceptance["solverReceiptSha256"] = serde_json::json!(forged_digest);
                let forged_pin = write_accepted_ledger(
                    ledger.path(),
                    &id,
                    &binding,
                    forged_outcome,
                    &forged_digest,
                    &store_json(evidence.path(), &forged_acceptance),
                );
                assert!(
                    read(&forged_pin).is_err(),
                    "qualified helper cannot claim direct solver proof"
                );
                forged_solver = solver.clone();
                forged_solver["registeredSymbol"] = serde_json::json!(format!("proof::{function}"));
                let forged_digest = store_json(evidence.path(), &forged_solver);
                forged_acceptance = acceptance.clone();
                forged_acceptance["solverReceiptSha256"] = serde_json::json!(forged_digest);
                let forged_pin = write_accepted_ledger(
                    ledger.path(),
                    &id,
                    &binding,
                    outcome,
                    &forged_digest,
                    &store_json(evidence.path(), &forged_acceptance),
                );
                assert!(
                    read(&forged_pin).is_err(),
                    "qualified helper receipt requires actual direct root anchor"
                );
            }
            let mut incomplete_capture = capture.clone();
            incomplete_capture["complete"] = serde_json::json!(false);
            let mut incomplete_solver = solver.clone();
            incomplete_solver["driverCaptureReceiptSha256"] =
                serde_json::json!(store_json(evidence.path(), &incomplete_capture));
            let incomplete_digest = store_json(evidence.path(), &incomplete_solver);
            let mut incomplete_acceptance = acceptance.clone();
            incomplete_acceptance["solverReceiptSha256"] = serde_json::json!(incomplete_digest);
            let incomplete_pin = write_accepted_ledger(
                ledger.path(),
                &id,
                &binding,
                outcome,
                &incomplete_digest,
                &store_json(evidence.path(), &incomplete_acceptance),
            );
            assert!(read(&incomplete_pin).is_err());
            incomplete_capture["complete"] = serde_json::json!(true);
            incomplete_capture["phaseReceipts"] = serde_json::json!([]);
            incomplete_solver["driverCaptureReceiptSha256"] =
                serde_json::json!(store_json(evidence.path(), &incomplete_capture));
            let missing_phase_digest = store_json(evidence.path(), &incomplete_solver);
            incomplete_acceptance["solverReceiptSha256"] = serde_json::json!(missing_phase_digest);
            let missing_phase_pin = write_accepted_ledger(
                ledger.path(),
                &id,
                &binding,
                outcome,
                &missing_phase_digest,
                &store_json(evidence.path(), &incomplete_acceptance),
            );
            assert!(read(&missing_phase_pin).is_err());
            let approved = write_accepted_ledger(
                ledger.path(),
                &id,
                &binding,
                outcome,
                &solver_digest,
                &acceptance_digest,
            );
            let stale_root = ProofBaseline {
                roots: BTreeMap::from([(
                    root.into(),
                    RootBinding {
                        digest: format!("sha256:{}", "b".repeat(64)),
                        objects: BTreeMap::from([(function.into(), kind)]),
                        shared_rules: BTreeMap::new(),
                    },
                )]),
            };
            let stale = read_ledger_index_with_evidence(
                ledger.path(),
                &approved,
                Some(evidence.path()),
                &stale_root,
                &expected_drivers,
            )
            .unwrap();
            assert!(stale.reusable(&current).is_empty());
            let expected = &expected_drivers[root];
            let wrong_producer = BTreeMap::from([(
                root.into(),
                DriverRootBinding {
                    sources: BTreeMap::from([
                        (root.into(), binding.clone()),
                        ("crates/fixture/src/producer.rs".into(), binding.clone()),
                    ]),
                    negative_phases: expected.negative_phases.clone(),
                    positive_symbols: expected.positive_symbols.clone(),
                },
            )]);
            let incomplete_producer = read_ledger_index_with_evidence(
                ledger.path(),
                &approved,
                Some(evidence.path()),
                &candidate,
                &wrong_producer,
            )
            .unwrap();
            assert!(incomplete_producer.reusable(&current).is_empty());
            if negative {
                let wrong_phase = BTreeMap::from([(
                    root.into(),
                    DriverRootBinding {
                        sources: expected.sources.clone(),
                        positive_symbols: expected.positive_symbols.clone(),
                        negative_phases: BTreeMap::from([(
                            "proof::rule".into(),
                            (
                                "other_phase".into(),
                                "other_cfg".into(),
                                "assert(false)".into(),
                            ),
                        )]),
                    },
                )]);
                assert!(
                    read_ledger_index_with_evidence(
                        ledger.path(),
                        &approved,
                        Some(evidence.path()),
                        &candidate,
                        &wrong_phase
                    )
                    .unwrap()
                    .reusable(&current)
                    .is_empty()
                );
            }

            assert!(
                index
                    .reusable(&BTreeMap::from([(
                        id.clone(),
                        format!("sha256:{}", "b".repeat(64))
                    )]))
                    .is_empty()
            );
            assert!(
                read_ledger_index_with_evidence(
                    ledger.path(),
                    &approved,
                    None,
                    &candidate,
                    &expected_drivers
                )
                .is_err()
            );
            let blob = evidence.path().join(&stdout[7..]);
            fs::write(&blob, b"unrelated solver stdout").unwrap();
            assert!(
                read(&approved)
                    .unwrap_err()
                    .contains("content digest mismatch")
            );
            store_json(evidence.path(), &raw);
            acceptance["solverReceiptSha256"] = serde_json::json!(stderr);
            let bad_acceptance = store_json(evidence.path(), &acceptance);
            let forged = write_accepted_ledger(
                ledger.path(),
                &id,
                &binding,
                outcome,
                &solver_digest,
                &bad_acceptance,
            );
            assert!(read(&forged).is_err());
            assert!(read(&approved).is_err());
            let approved = write_accepted_ledger(
                ledger.path(),
                &id,
                &binding,
                outcome,
                &solver_digest,
                &acceptance_digest,
            );
            let wrong_kind = ProofBaseline {
                roots: BTreeMap::from([(
                    root.into(),
                    RootBinding {
                        digest: binding.clone(),
                        objects: BTreeMap::from([(
                            function.into(),
                            if kind == ProofKind::Positive {
                                ProofKind::Spec
                            } else {
                                ProofKind::Positive
                            },
                        )]),
                        shared_rules: BTreeMap::new(),
                    },
                )]),
            };
            assert!(
                read_ledger_index_with_evidence(
                    ledger.path(),
                    &approved,
                    Some(evidence.path()),
                    &wrong_kind,
                    &expected_drivers,
                )
                .is_err()
            );
            if negative {
                solver["assertion"] = serde_json::json!("assert(true)");
                let bad_solver = store_json(evidence.path(), &solver);
                acceptance["solverReceiptSha256"] = serde_json::json!(bad_solver);
                let joined_acceptance = store_json(evidence.path(), &acceptance);
                let bad = write_accepted_ledger(
                    ledger.path(),
                    &id,
                    &binding,
                    outcome,
                    &bad_solver,
                    &joined_acceptance,
                );
                assert!(read(&bad).unwrap_err().contains("driver phase"));
            }
        }
    }

    #[test]
    fn evidence_blob_cannot_exceed_driver_capture_bound() {
        let directory = tempfile::tempdir().unwrap();
        let digest = format!("sha256:{}", "a".repeat(64));
        let file = fs::File::create(directory.path().join(&digest[7..])).unwrap();
        file.set_len(EVIDENCE_BLOB_LIMIT + 1).unwrap();
        assert!(
            read_blob(directory.path(), &digest)
                .unwrap_err()
                .contains("size exceeds bound")
        );
        #[cfg(unix)]
        {
            let another = format!("sha256:{}", "b".repeat(64));
            std::os::unix::fs::symlink(
                directory.path().join(&digest[7..]),
                directory.path().join(&another[7..]),
            )
            .unwrap();
            assert!(read_blob(directory.path(), &another).is_err());
        }
    }

    #[test]
    fn only_changed_missing_or_retired_objects_require_new_review() {
        let current = BTreeMap::from([
            (String::from("a"), String::from("1")),
            (String::from("b"), String::from("2")),
            (String::from("c"), String::from("3")),
        ]);
        let recorded = BTreeMap::from([
            (String::from("a"), String::from("1")),
            (String::from("b"), String::from("old")),
            (String::from("d"), String::from("4")),
        ]);
        assert_eq!(
            freshness(&current, &recorded),
            ReviewFreshness {
                unchanged_input: vec!["a".into()],
                stale_input: vec!["b".into()],
                unreviewed: vec!["c".into()],
                no_longer_registered: vec!["d".into()]
            }
        );
    }
}
