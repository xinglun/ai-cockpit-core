use super::*;
use super::{
    review_binding::{
        compare_review, decode_review, driver_bindings, object_bindings, snapshot_review,
        source_units::{SourceUnit, SourceUnitInventory},
    },
    review_ledger::read_ledger_index_with_evidence,
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Classification {
    FormalRule,
    PhysicalWitness,
    TcbStructuralWitness,
    NonBusinessReviewed,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CoverageRecord {
    source_sha256: String,
    obligation_inventory_sha256: String,
    obligations: BTreeMap<String, ObligationCoverage>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ObligationCoverage {
    classification: Classification,
    witness_references: Vec<String>,
    rationale: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReviewedObligationInventory {
    schema_version: u32,
    state: String,
    review_binding_sha256: String,
    source_path: String,
    source_sha256: String,
    obligations: BTreeMap<String, Classification>,
    unit_obligations: BTreeMap<String, Vec<String>>,
    completeness_evidence_sha256: String,
    conclusion: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SourceCoverage {
    schema_version: u32,
    scope: String,
    review_binding_sha256: String,
    sources: BTreeMap<String, CoverageRecord>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReviewedWitness {
    schema_version: u32,
    state: String,
    review_binding_sha256: String,
    source_path: String,
    source_sha256: String,
    production_obligation_id: String,
    classification: Classification,
    witness_evidence_sha256: String,
    conclusion: String,
}

#[derive(Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CorrespondenceBinding {
    review_binding_sha256: String,
    source_path: String,
    source_sha256: String,
    production_obligation_id: String,
    proof_object_id: String,
    proof_input_binding: String,
    proof_input_shape: formal_proof_inventory::ProofInputShape,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReviewedCorrespondence {
    schema_version: u32,
    state: String,
    binding: CorrespondenceBinding,
    correspondence_evidence_sha256: String,
    boolean_domain_exception_sha256: Option<String>,
    conclusion: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReviewedBooleanDomain {
    schema_version: u32,
    state: String,
    binding: CorrespondenceBinding,
    domain_evidence_sha256: String,
    conclusion: String,
}

struct EligibleProof {
    input_binding: String,
    input_shape: formal_proof_inventory::ProofInputShape,
}

type FormalReferences = BTreeMap<String, BTreeMap<String, EligibleProof>>;

fn validate_correspondence(
    context: &CoverageContext<'_>,
    path: &str,
    source_sha256: &str,
    reference: &str,
) -> Result<(String, String), String> {
    let bytes = super::review_ledger::read_blob(context.evidence, reference)?;
    cockpit_protocol::strict_json::reject_duplicate_json_keys(&bytes)?;
    let review: ReviewedCorrespondence =
        serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    let binding = &review.binding;
    let eligible = context
        .formal_references
        .get(path)
        .and_then(|proofs| proofs.get(&binding.proof_object_id))
        .ok_or_else(|| {
            format!("correspondence proof is not an accepted positive bound to {path}")
        })?;
    if review.schema_version != 1
        || review.state != "independently_reviewed"
        || review.conclusion.trim().is_empty()
        || binding.review_binding_sha256 != context.baseline_digest
        || binding.source_path != path
        || binding.source_sha256 != source_sha256
        || binding.production_obligation_id.trim().is_empty()
        || binding.proof_input_binding != eligible.input_binding
        || binding.proof_input_shape != eligible.input_shape
        || eligible.input_shape.kind != ProofKind::Positive
        || eligible.input_shape.unclassified_parameters != 0
    {
        return Err(format!(
            "missing or mismatched independent proof correspondence: {path}"
        ));
    }
    super::review_ledger::read_blob(context.evidence, &review.correspondence_evidence_sha256)?;
    match (
        eligible.input_shape.projected_boolean_only,
        review.boolean_domain_exception_sha256,
    ) {
        (true, Some(exception)) => {
            let bytes = super::review_ledger::read_blob(context.evidence, &exception)?;
            cockpit_protocol::strict_json::reject_duplicate_json_keys(&bytes)?;
            let domain: ReviewedBooleanDomain =
                serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
            if domain.schema_version != 1
                || domain.state != "confirmed_genuine_boolean_domain"
                || domain.binding != *binding
                || domain.conclusion.trim().is_empty()
            {
                return Err(format!(
                    "Boolean domain exception does not bind exact source and obligation: {path}"
                ));
            }
            super::review_ledger::read_blob(context.evidence, &domain.domain_evidence_sha256)?;
        }
        (true, None) => {
            return Err(format!(
                "projected Boolean-only business proof requires independent genuine Boolean-domain evidence: {path}"
            ));
        }
        (false, Some(_)) => {
            return Err(format!(
                "unexpected Boolean-domain exception for non-Boolean proof: {path}"
            ));
        }
        (false, None) => {}
    }
    Ok((
        binding.production_obligation_id.clone(),
        binding.proof_object_id.clone(),
    ))
}

struct CoverageContext<'a> {
    baseline_digest: &'a str,
    sources: &'a BTreeMap<String, String>,
    source_units: &'a SourceUnitInventory,
    formal_references: &'a FormalReferences,
    evidence: &'a Path,
}

fn validate_unit_coverage(
    path: &str,
    units: &BTreeMap<String, SourceUnit>,
    inventory: &ReviewedObligationInventory,
) -> Result<(), String> {
    if units.is_empty() || !units.keys().eq(inventory.unit_obligations.keys()) {
        return Err(format!(
            "missing, extra or stale mechanical Rust declaration units: {path}"
        ));
    }
    let mut mapped = BTreeSet::new();
    for (id, unit) in units {
        let obligations = &inventory.unit_obligations[id];
        let unique: BTreeSet<_> = obligations.iter().collect();
        if obligations.is_empty()
            || unique.len() != obligations.len()
            || unique
                .iter()
                .any(|id| !inventory.obligations.contains_key(*id))
        {
            return Err(format!(
                "missing, duplicate or unknown source unit obligation mapping: {path}::{id}"
            ));
        }
        if unit.opaque
            && !unique.iter().any(|id| {
                inventory
                    .obligations
                    .get(*id)
                    .is_some_and(|classification| *classification != Classification::FormalRule)
            })
        {
            return Err(format!(
                "opaque or generated source unit requires independently reviewed non-formal disposition: {path}::{id}"
            ));
        }
        mapped.extend(unique);
    }
    if !inventory.obligations.keys().eq(mapped) {
        return Err(format!(
            "source obligation is not bound to a current mechanical unit: {path}"
        ));
    }
    Ok(())
}

fn validate_coverage(
    bytes: &[u8],
    expected_digest: &str,
    context: &CoverageContext<'_>,
) -> Result<usize, String> {
    if digest(bytes) != expected_digest {
        return Err("independently supplied source coverage digest mismatch".into());
    }
    cockpit_protocol::strict_json::reject_duplicate_json_keys(bytes)?;
    let coverage: SourceCoverage =
        serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    if coverage.schema_version != 3
        || coverage.scope != "repository_rust_sources_v1"
        || coverage.review_binding_sha256 != context.baseline_digest
        || context.sources.is_empty()
        || !context.sources.keys().eq(context.source_units.keys())
        || !coverage.sources.keys().eq(context.sources.keys())
    {
        return Err(
            "source coverage does not exactly classify the independently reviewed census".into(),
        );
    }
    let mut obligation_count = 0usize;
    for (path, record) in coverage.sources {
        if context.sources.get(&path) != Some(&record.source_sha256)
            || record.obligations.is_empty()
        {
            return Err(format!("incomplete or stale source coverage: {path}"));
        }
        let inventory_bytes =
            super::review_ledger::read_blob(context.evidence, &record.obligation_inventory_sha256)?;
        cockpit_protocol::strict_json::reject_duplicate_json_keys(&inventory_bytes)?;
        let inventory: ReviewedObligationInventory =
            serde_json::from_slice(&inventory_bytes).map_err(|error| error.to_string())?;
        if inventory.schema_version != 2
            || inventory.state != "independently_reviewed_complete_obligation_inventory"
            || inventory.review_binding_sha256 != context.baseline_digest
            || inventory.source_path != path
            || inventory.source_sha256 != record.source_sha256
            || inventory.conclusion.trim().is_empty()
            || inventory.obligations.keys().any(|id| id.trim().is_empty())
            || !inventory
                .obligations
                .iter()
                .map(|(id, class)| (id, *class))
                .eq(record
                    .obligations
                    .iter()
                    .map(|(id, obligation)| (id, obligation.classification)))
        {
            return Err(format!(
                "incomplete, extra, stale or differently classified independent source obligation inventory: {path}"
            ));
        }
        validate_unit_coverage(&path, &context.source_units[&path], &inventory)?;
        super::review_ledger::read_blob(context.evidence, &inventory.completeness_evidence_sha256)?;
        obligation_count = obligation_count
            .checked_add(record.obligations.len())
            .ok_or("source obligation count overflow")?;
        for (obligation_id, obligation) in record.obligations {
            if obligation.rationale.trim().is_empty()
                || obligation.witness_references.is_empty()
                || obligation
                    .witness_references
                    .iter()
                    .collect::<BTreeSet<_>>()
                    .len()
                    != obligation.witness_references.len()
            {
                return Err(format!(
                    "missing or duplicate obligation evidence: {path}::{obligation_id}"
                ));
            }
            let mut correspondences = BTreeSet::new();
            for reference in &obligation.witness_references {
                if obligation.classification == Classification::FormalRule {
                    let correspondence =
                        validate_correspondence(context, &path, &record.source_sha256, reference)?;
                    if correspondence.0 != obligation_id || !correspondences.insert(correspondence)
                    {
                        return Err(format!(
                            "unexpected or duplicate source-obligation proof correspondence: {path}::{obligation_id}"
                        ));
                    }
                } else {
                    let bytes = super::review_ledger::read_blob(context.evidence, reference)?;
                    cockpit_protocol::strict_json::reject_duplicate_json_keys(&bytes)?;
                    let witness: ReviewedWitness =
                        serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
                    if witness.schema_version != 2
                        || witness.state != "independently_reviewed"
                        || witness.review_binding_sha256 != context.baseline_digest
                        || witness.source_path != path
                        || witness.source_sha256 != record.source_sha256
                        || witness.production_obligation_id != obligation_id
                        || witness.classification != obligation.classification
                        || witness.conclusion.trim().is_empty()
                    {
                        return Err(format!(
                            "unmatched independently reviewed witness: {path}::{obligation_id}"
                        ));
                    }
                    super::review_ledger::read_blob(
                        context.evidence,
                        &witness.witness_evidence_sha256,
                    )?;
                }
            }
        }
    }
    Ok(obligation_count)
}

fn digest(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

fn require_complete(
    current: &BTreeMap<String, String>,
    recorded: &BTreeMap<String, String>,
    accepted: &BTreeSet<String>,
) -> Result<(), String> {
    if current.is_empty() || current != recorded {
        return Err("ledger object inventory or input binding is missing, stale or extra".into());
    }
    if !current.keys().eq(accepted.iter()) {
        return Err(format!(
            "independent acceptance missing for {} of {} current objects",
            current.keys().filter(|id| !accepted.contains(*id)).count(),
            current.len()
        ));
    }
    Ok(())
}

pub(crate) struct AdmissionInputs<'a> {
    pub(crate) repository: &'a Path,
    pub(crate) registry: &'a Path,
    pub(crate) baseline: &'a Path,
    pub(crate) baseline_digest: &'a str,
    pub(crate) ledger: &'a Path,
    pub(crate) ledger_digest: &'a str,
    pub(crate) evidence: &'a Path,
    pub(crate) coverage: &'a Path,
    pub(crate) coverage_digest: &'a str,
}

fn outside_candidate(repository: &Path, path: &Path) -> Result<std::path::PathBuf, String> {
    let canonical = path
        .canonicalize()
        .map_err(|error| format!("{}: {error}", path.display()))?;
    if canonical.starts_with(repository) {
        return Err(format!(
            "trusted admission input must be supplied separately from candidate checkout: {}",
            canonical.display()
        ));
    }
    Ok(canonical)
}

pub(crate) fn admit(inputs: AdmissionInputs<'_>) -> Result<serde_json::Value, String> {
    let root = inputs
        .repository
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let baseline = outside_candidate(&root, inputs.baseline)?;
    let ledger = outside_candidate(&root, inputs.ledger)?;
    let evidence = outside_candidate(&root, inputs.evidence)?;
    let coverage = outside_candidate(&root, inputs.coverage)?;
    if !super::directory(&evidence)? {
        return Err("missing independently supplied evidence directory".into());
    }
    let candidate = snapshot_review(
        &root,
        &fs::read(inputs.registry).map_err(|error| error.to_string())?,
    )?;
    let trusted = decode_review(
        &fs::read(baseline).map_err(|error| error.to_string())?,
        inputs.baseline_digest,
    )?;
    compare_review(&trusted, &candidate)?;
    if trusted.proof_input_shapes() != candidate.proof_input_shapes() {
        return Err(
            "trusted proof input shape inventory differs from candidate actual input shapes".into(),
        );
    }
    let current = object_bindings(&candidate)?;
    let drivers = driver_bindings(&candidate)?;
    let index = read_ledger_index_with_evidence(
        &ledger,
        inputs.ledger_digest,
        Some(&evidence),
        candidate.proof_baseline(),
        &drivers,
    )?;
    let accepted = index
        .reusable(&current)
        .into_iter()
        .collect::<BTreeSet<_>>();
    require_complete(&current, &index.bindings, &accepted)?;
    let mut formal_references = FormalReferences::new();
    for (root_path, root) in &candidate.proof_baseline().roots {
        for (name, kind) in &root.objects {
            if *kind != ProofKind::Positive {
                continue;
            }
            let id = format!("{root_path}::{name}");
            if accepted.contains(&id) {
                let driver = drivers
                    .get(root_path)
                    .ok_or("missing driver binding for accepted proof root")?;
                for (source, source_digest) in &driver.sources {
                    if candidate.census_sources()?.get(source) == Some(source_digest) {
                        formal_references.entry(source.clone()).or_default().insert(
                            id.clone(),
                            EligibleProof {
                                input_binding: current
                                    .get(&id)
                                    .ok_or("missing exact positive object binding")?
                                    .clone(),
                                input_shape: candidate
                                    .proof_input_shapes()
                                    .get(&id)
                                    .ok_or("missing actual positive object input shape")?
                                    .clone(),
                            },
                        );
                    }
                }
            }
        }
    }
    let sources = candidate.census_sources()?;
    let obligation_count = validate_coverage(
        &fs::read(coverage).map_err(|error| error.to_string())?,
        inputs.coverage_digest,
        &CoverageContext {
            baseline_digest: inputs.baseline_digest,
            sources,
            source_units: candidate.source_units()?,
            formal_references: &formal_references,
            evidence: &evidence,
        },
    )?;
    if snapshot_review(
        &root,
        &fs::read(inputs.registry).map_err(|error| error.to_string())?,
    )? != candidate
    {
        return Err("candidate review inputs changed during admission".into());
    }
    Ok(serde_json::json!({
        "schemaVersion": 1,
        "kind": "proof_review_admission",
        "state": "accepted",
        "reviewBindingSha256": inputs.baseline_digest,
        "ledgerSha256": inputs.ledger_digest,
        "sourceCoverageSha256": inputs.coverage_digest,
        "sourceCoverageSchemaVersion": 3,
        "classifiedProductionObligationCount": obligation_count,
        "acceptedObjectCount": accepted.len(),
        "classifiedSourceCount": sources.len(),
        "classifiedMechanicalSourceUnitCount": candidate.source_units()?.values().map(BTreeMap::len).sum::<usize>(),
        "classifiedGroupedSourceMemberCount": candidate.source_units()?.values().flat_map(BTreeMap::values).map(SourceUnit::grouped_members).sum::<usize>(),
        "classifiedGroupedOpaqueSourceMemberCount": candidate.source_units()?.values().flat_map(BTreeMap::values).map(SourceUnit::grouped_opaque_members).sum::<usize>(),
        "mechanicalUnitsProveSemanticCompleteness": false,
        "scope": "repository_rust_sources_v1",
        "trustAuthority": "externally_supplied_pins_required_not_authenticated_by_this_command"
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actual_units_cannot_be_omitted_or_mapped_to_invalid_or_unreviewed_opaque_obligations() {
        use super::super::review_binding::source_units::units;
        let initial = units("fn admitted() {}").unwrap();
        let changed = units("fn admitted() {} fn omitted() {}").unwrap();
        let mut inventory = ReviewedObligationInventory {
            schema_version: 2,
            state: "independently_reviewed_complete_obligation_inventory".into(),
            review_binding_sha256: digest(b"fixture"),
            source_path: "fixture.rs".into(),
            source_sha256: digest(b"fixture"),
            obligations: BTreeMap::from([("rule".into(), Classification::FormalRule)]),
            unit_obligations: initial
                .keys()
                .map(|id| (id.clone(), vec!["rule".into()]))
                .collect(),
            completeness_evidence_sha256: digest(b"fixture"),
            conclusion: "synthetic unit reconciliation fixture".into(),
        };
        assert!(validate_unit_coverage("fixture.rs", &initial, &inventory).is_ok());
        assert!(validate_unit_coverage("fixture.rs", &changed, &inventory).is_err());
        let mut changed_mapping = inventory.unit_obligations.clone();
        changed_mapping.insert("extra".into(), vec!["rule".into()]);
        inventory.unit_obligations = changed_mapping;
        assert!(validate_unit_coverage("fixture.rs", &initial, &inventory).is_err());
        inventory.unit_obligations.remove("extra");
        let first = initial.keys().next().unwrap().clone();
        inventory
            .unit_obligations
            .insert(first.clone(), vec!["rule".into(), "rule".into()]);
        assert!(validate_unit_coverage("fixture.rs", &initial, &inventory).is_err());
        inventory
            .unit_obligations
            .insert(first.clone(), vec!["unknown".into()]);
        assert!(validate_unit_coverage("fixture.rs", &initial, &inventory).is_err());
        inventory
            .unit_obligations
            .insert(first, vec!["rule".into()]);
        inventory
            .obligations
            .insert("unmapped".into(), Classification::PhysicalWitness);
        assert!(validate_unit_coverage("fixture.rs", &initial, &inventory).is_err());
        inventory.obligations.remove("unmapped");

        let mixed = units("#[cfg(unix)] fn admitted() { opaque!(); }").unwrap();
        inventory.unit_obligations = mixed
            .keys()
            .map(|id| (id.clone(), vec!["rule".into()]))
            .collect();
        assert!(validate_unit_coverage("fixture.rs", &mixed, &inventory).is_err());
        inventory
            .obligations
            .insert("opaque".into(), Classification::TcbStructuralWitness);
        for (id, unit) in &mixed {
            if unit.opaque {
                inventory
                    .unit_obligations
                    .insert(id.clone(), vec!["opaque".into()]);
            }
        }
        assert!(validate_unit_coverage("fixture.rs", &mixed, &inventory).is_ok());
        let cfg_changed = units("#[cfg(windows)] fn admitted() { opaque!(); }").unwrap();
        assert!(validate_unit_coverage("fixture.rs", &cfg_changed, &inventory).is_err());
        let macro_changed = units("#[cfg(unix)] fn admitted() { other!(); }").unwrap();
        assert!(validate_unit_coverage("fixture.rs", &macro_changed, &inventory).is_err());
    }

    #[test]
    fn pinned_current_file_and_valid_witness_cannot_hide_an_omitted_function() {
        use super::super::review_binding::source_units::units;
        let temp = tempfile::tempdir().unwrap();
        let path = "crates/example/src/business.rs";
        let previous_source = "fn reviewed() {}";
        let current_source = "fn reviewed() {} fn omitted() {}";
        let source_digest = digest(current_source.as_bytes());
        let baseline = digest(b"independently pinned current baseline fixture");
        let sources = BTreeMap::from([(path.into(), source_digest.clone())]);
        let source_units = BTreeMap::from([(path.into(), units(current_source).unwrap())]);
        let formal = BTreeMap::new();
        let context = CoverageContext {
            baseline_digest: &baseline,
            sources: &sources,
            source_units: &source_units,
            formal_references: &formal,
            evidence: temp.path(),
        };
        let witness = serde_json::json!({
            "schemaVersion": 2, "state": "independently_reviewed",
            "reviewBindingSha256": baseline, "sourcePath": path, "sourceSha256": source_digest,
            "productionObligationId": "observed", "classification": "physical_witness",
            "witnessEvidenceSha256": store_blob(temp.path(), b"fixture physical witness"),
            "conclusion": "synthetic reviewed witness"
        });
        let witness_reference = store_blob(temp.path(), &serde_json::to_vec(&witness).unwrap());
        let mut inventory = ReviewedObligationInventory {
            schema_version: 2,
            state: "independently_reviewed_complete_obligation_inventory".into(),
            review_binding_sha256: baseline.clone(),
            source_path: path.into(),
            source_sha256: source_digest.clone(),
            obligations: BTreeMap::from([("observed".into(), Classification::PhysicalWitness)]),
            unit_obligations: units(previous_source)
                .unwrap()
                .into_keys()
                .map(|id| (id, vec!["observed".into()]))
                .collect(),
            completeness_evidence_sha256: store_blob(temp.path(), b"fixture inventory evidence"),
            conclusion: "synthetic claimed complete review".into(),
        };
        let mut coverage = SourceCoverage {
            schema_version: 3,
            scope: "repository_rust_sources_v1".into(),
            review_binding_sha256: baseline.clone(),
            sources: BTreeMap::from([(
                path.into(),
                CoverageRecord {
                    source_sha256: source_digest.clone(),
                    obligation_inventory_sha256: store_blob(
                        temp.path(),
                        &serde_json::to_vec(&inventory).unwrap(),
                    ),
                    obligations: BTreeMap::from([(
                        "observed".into(),
                        ObligationCoverage {
                            classification: Classification::PhysicalWitness,
                            witness_references: vec![witness_reference],
                            rationale: "synthetic review".into(),
                        },
                    )]),
                },
            )]),
        };
        let verify = |coverage: &SourceCoverage| {
            let bytes = serde_json::to_vec(coverage).unwrap();
            validate_coverage(&bytes, &digest(&bytes), &context)
        };
        assert!(
            verify(&coverage)
                .unwrap_err()
                .contains("mechanical Rust declaration units")
        );
        inventory.unit_obligations = source_units[path]
            .keys()
            .map(|id| (id.clone(), vec!["observed".into()]))
            .collect();
        coverage
            .sources
            .get_mut(path)
            .unwrap()
            .obligation_inventory_sha256 =
            store_blob(temp.path(), &serde_json::to_vec(&inventory).unwrap());
        assert_eq!(verify(&coverage).unwrap(), 1);
    }

    #[test]
    fn complete_objects_require_exact_accepted_set() {
        let current = BTreeMap::from([("a".into(), digest(b"a")), ("b".into(), digest(b"b"))]);
        let accepted = BTreeSet::from(["a".into(), "b".into()]);
        assert!(require_complete(&current, &current, &accepted).is_ok());
        assert!(require_complete(&current, &current, &BTreeSet::from(["a".into()])).is_err());
        assert!(require_complete(&current, &BTreeMap::new(), &accepted).is_err());
        let mut stale = current.clone();
        stale.insert("b".into(), digest(b"stale"));
        assert!(require_complete(&current, &stale, &accepted).is_err());
        stale = current.clone();
        stale.insert("extra".into(), digest(b"extra"));
        assert!(require_complete(&current, &stale, &accepted).is_err());
    }

    fn store_blob(directory: &Path, bytes: &[u8]) -> String {
        let sha = digest(bytes);
        fs::write(directory.join(&sha[7..]), bytes).unwrap();
        sha
    }

    fn shape(projected: bool) -> formal_proof_inventory::ProofInputShape {
        let source = if projected {
            "verus! { fn prove(accepted: bool) -> bool { accepted } }"
        } else {
            "verus! { fn prove(id: u64) -> bool { id == 42 } }"
        };
        formal_proof_inventory::parse_input_shapes(source)
            .unwrap()
            .remove("prove")
            .unwrap()
    }

    fn obligation_mut<'a>(
        coverage: &'a mut SourceCoverage,
        source: &str,
        obligation: &str,
    ) -> &'a mut ObligationCoverage {
        coverage
            .sources
            .get_mut(source)
            .unwrap()
            .obligations
            .get_mut(obligation)
            .unwrap()
    }

    fn fixture_units() -> BTreeMap<String, SourceUnit> {
        super::super::review_binding::source_units::units("fn reviewed_fixture() {}").unwrap()
    }

    fn inventory_receipt(
        directory: &Path,
        baseline: &str,
        source: &str,
        source_sha256: &str,
        obligations: BTreeMap<String, Classification>,
    ) -> String {
        let unit_obligations = fixture_units()
            .into_keys()
            .map(|id| (id, obligations.keys().cloned().collect()))
            .collect();
        let inventory = ReviewedObligationInventory {
            schema_version: 2,
            state: "independently_reviewed_complete_obligation_inventory".into(),
            review_binding_sha256: baseline.into(),
            source_path: source.into(),
            source_sha256: source_sha256.into(),
            obligations,
            unit_obligations,
            completeness_evidence_sha256: store_blob(
                directory,
                b"synthetic independent obligation inventory evidence",
            ),
            conclusion: "Reviewed fixture complete inventory".into(),
        };
        store_blob(directory, &serde_json::to_vec(&inventory).unwrap())
    }

    #[test]
    fn coverage_requires_independent_exact_source_obligation_correspondence() {
        let temp = tempfile::tempdir().unwrap();
        let source = "crates/example/src/lib.rs";
        let proof = "crates/example/tests/formal/rule.rs::prove";
        let second_proof = "crates/example/tests/formal/rule.rs::prove_second";
        let second_input = digest(b"second proof input");
        let source_digest = digest(b"rule");
        let baseline = digest(b"externally reviewed baseline");
        let input = digest(b"exact proof input binding");
        let sources = BTreeMap::from([(source.into(), source_digest.clone())]);
        let reviewed_shape = shape(false);
        let formal_references = BTreeMap::from([(
            source.into(),
            BTreeMap::from([
                (
                    proof.into(),
                    EligibleProof {
                        input_binding: input.clone(),
                        input_shape: reviewed_shape.clone(),
                    },
                ),
                (
                    second_proof.into(),
                    EligibleProof {
                        input_binding: second_input.clone(),
                        input_shape: reviewed_shape.clone(),
                    },
                ),
            ]),
        )]);
        let mut coverage = SourceCoverage {
            schema_version: 3,
            scope: "repository_rust_sources_v1".into(),
            review_binding_sha256: baseline.clone(),
            sources: BTreeMap::from([(
                source.into(),
                CoverageRecord {
                    source_sha256: source_digest.clone(),
                    obligation_inventory_sha256: String::new(),
                    obligations: BTreeMap::from([(
                        "check_exact_id".into(),
                        ObligationCoverage {
                            classification: Classification::FormalRule,
                            witness_references: vec![proof.into()],
                            rationale: "Independent review of actual production call chain".into(),
                        },
                    )]),
                },
            )]),
        };
        let context = CoverageContext {
            baseline_digest: &baseline,
            sources: &sources,
            source_units: &sources
                .keys()
                .map(|path| (path.clone(), fixture_units()))
                .collect(),
            formal_references: &formal_references,
            evidence: temp.path(),
        };
        let verify = |coverage: &SourceCoverage, expected: Option<&str>| {
            let bytes = serde_json::to_vec(coverage).unwrap();
            let actual = digest(&bytes);
            validate_coverage(&bytes, expected.unwrap_or(&actual), &context)
        };
        assert!(
            verify(&coverage, None).is_err(),
            "root membership must not substitute for independent obligation correspondence"
        );
        let mut receipt = ReviewedCorrespondence {
            schema_version: 1,
            state: "independently_reviewed".into(),
            binding: CorrespondenceBinding {
                review_binding_sha256: baseline.clone(),
                source_path: source.into(),
                source_sha256: source_digest.clone(),
                production_obligation_id: "check_exact_id".into(),
                proof_object_id: proof.into(),
                proof_input_binding: input,
                proof_input_shape: reviewed_shape,
            },
            correspondence_evidence_sha256: store_blob(
                temp.path(),
                b"synthetic reviewed native correspondence evidence",
            ),
            boolean_domain_exception_sha256: None,
            conclusion: "Reviewed fixture rule".into(),
        };
        let set_receipt = |coverage: &mut SourceCoverage, receipt: &ReviewedCorrespondence| {
            obligation_mut(coverage, source, "check_exact_id").witness_references =
                vec![store_blob(
                    temp.path(),
                    &serde_json::to_vec(receipt).unwrap(),
                )];
        };
        set_receipt(&mut coverage, &receipt);
        assert!(
            verify(&coverage, None).is_err(),
            "a valid individual proof cannot establish a complete source obligation inventory"
        );
        let formal_inventory =
            BTreeMap::from([("check_exact_id".into(), Classification::FormalRule)]);
        coverage
            .sources
            .get_mut(source)
            .unwrap()
            .obligation_inventory_sha256 = inventory_receipt(
            temp.path(),
            &baseline,
            source,
            &source_digest,
            formal_inventory.clone(),
        );
        assert_eq!(verify(&coverage, None).unwrap(), 1);
        let first_reference =
            coverage.sources[source].obligations["check_exact_id"].witness_references[0].clone();
        let mut second: ReviewedCorrespondence =
            serde_json::from_value(serde_json::to_value(&receipt).unwrap()).unwrap();
        second.binding.proof_object_id = second_proof.into();
        second.binding.proof_input_binding = second_input;
        obligation_mut(&mut coverage, source, "check_exact_id")
            .witness_references
            .push(store_blob(
                temp.path(),
                &serde_json::to_vec(&second).unwrap(),
            ));
        assert_eq!(verify(&coverage, None).unwrap(), 1);
        obligation_mut(&mut coverage, source, "check_exact_id").witness_references =
            vec![first_reference];
        let mut mixed_inventory = formal_inventory.clone();
        mixed_inventory.insert(
            "observe_fs_identity".into(),
            Classification::PhysicalWitness,
        );
        coverage
            .sources
            .get_mut(source)
            .unwrap()
            .obligation_inventory_sha256 = inventory_receipt(
            temp.path(),
            &baseline,
            source,
            &source_digest,
            mixed_inventory,
        );
        assert!(
            verify(&coverage, None).is_err(),
            "one valid proof may not hide a required second obligation"
        );
        let physical_receipt = serde_json::json!({"schemaVersion":2,"state":"independently_reviewed","reviewBindingSha256":baseline,"sourcePath":source,"sourceSha256":source_digest,"productionObligationId":"observe_fs_identity","classification":"physical_witness","witnessEvidenceSha256":store_blob(temp.path(), b"synthetic raw physical witness"),"conclusion":"Reviewed physical witness"});
        let physical_reference =
            store_blob(temp.path(), &serde_json::to_vec(&physical_receipt).unwrap());
        coverage
            .sources
            .get_mut(source)
            .unwrap()
            .obligations
            .insert(
                "observe_fs_identity".into(),
                ObligationCoverage {
                    classification: Classification::PhysicalWitness,
                    witness_references: vec![physical_reference.clone()],
                    rationale: "Physical witness".into(),
                },
            );
        assert_eq!(verify(&coverage, None).unwrap(), 2);
        coverage
            .sources
            .get_mut(source)
            .unwrap()
            .obligations
            .insert(
                "extra".into(),
                ObligationCoverage {
                    classification: Classification::PhysicalWitness,
                    witness_references: vec![physical_reference.clone()],
                    rationale: "Unapproved obligation".into(),
                },
            );
        assert!(verify(&coverage, None).is_err());
        coverage
            .sources
            .get_mut(source)
            .unwrap()
            .obligations
            .remove("extra");
        obligation_mut(&mut coverage, source, "observe_fs_identity").classification =
            Classification::TcbStructuralWitness;
        assert!(verify(&coverage, None).is_err());
        obligation_mut(&mut coverage, source, "observe_fs_identity").classification =
            Classification::PhysicalWitness;
        obligation_mut(&mut coverage, source, "observe_fs_identity")
            .witness_references
            .clear();
        assert!(verify(&coverage, None).is_err());
        obligation_mut(&mut coverage, source, "observe_fs_identity").witness_references =
            vec![physical_reference];
        assert_eq!(verify(&coverage, None).unwrap(), 2);

        assert!(verify(&coverage, Some(&digest(b"other authority"))).is_err());
        coverage.schema_version = 2;
        assert!(verify(&coverage, None).is_err());
        coverage.schema_version = 3;
        receipt.state = "pending".into();
        set_receipt(&mut coverage, &receipt);
        assert!(verify(&coverage, None).is_err());
        receipt.state = "independently_reviewed".into();
        receipt.binding.proof_object_id = "crates/example/tests/formal/rule.rs::unrelated".into();
        set_receipt(&mut coverage, &receipt);
        assert!(verify(&coverage, None).is_err());
        receipt.binding.proof_object_id = proof.into();
        receipt.binding.production_obligation_id = "unapproved_other_obligation".into();
        set_receipt(&mut coverage, &receipt);
        assert!(verify(&coverage, None).is_err());
        receipt.binding.production_obligation_id = "check_exact_id".into();
        receipt.binding.proof_input_shape = shape(true);
        set_receipt(&mut coverage, &receipt);
        assert!(verify(&coverage, None).is_err());
        receipt.binding.proof_input_shape = shape(false);
        receipt.binding.source_path = "crates/other/src/lib.rs".into();
        set_receipt(&mut coverage, &receipt);
        assert!(verify(&coverage, None).is_err());
        receipt.binding.source_path = source.into();
        set_receipt(&mut coverage, &receipt);
        coverage.sources.get_mut(source).unwrap().source_sha256 = digest(b"stale");
        assert!(verify(&coverage, None).is_err());
        coverage.sources.clear();
        assert!(verify(&coverage, None).is_err());
    }

    #[test]
    fn projected_boolean_only_requires_separately_pinned_exact_genuine_domain_exception() {
        let temp = tempfile::tempdir().unwrap();
        let source = "crates/example/src/lib.rs";
        let proof = "crates/example/tests/formal/rule.rs::prove";
        let source_digest = digest(b"rule");
        let baseline = digest(b"reviewed baseline");
        let input = digest(b"proof object input binding");
        let sources = BTreeMap::from([(source.into(), source_digest.clone())]);
        let actual_shape = shape(true);
        assert!(actual_shape.projected_boolean_only);
        let formal_references = BTreeMap::from([(
            source.into(),
            BTreeMap::from([(
                proof.into(),
                EligibleProof {
                    input_binding: input.clone(),
                    input_shape: actual_shape.clone(),
                },
            )]),
        )]);
        let context = CoverageContext {
            baseline_digest: &baseline,
            sources: &sources,
            source_units: &sources
                .keys()
                .map(|path| (path.clone(), fixture_units()))
                .collect(),
            formal_references: &formal_references,
            evidence: temp.path(),
        };
        let mut receipt = ReviewedCorrespondence {
            schema_version: 1,
            state: "independently_reviewed".into(),
            binding: CorrespondenceBinding {
                review_binding_sha256: baseline.clone(),
                source_path: source.into(),
                source_sha256: source_digest.clone(),
                production_obligation_id: "genuine_boolean_domain".into(),
                proof_object_id: proof.into(),
                proof_input_binding: input,
                proof_input_shape: actual_shape,
            },
            correspondence_evidence_sha256: store_blob(
                temp.path(),
                b"synthetic correspondence evidence",
            ),
            boolean_domain_exception_sha256: None,
            conclusion: "Reviewed fixture".into(),
        };
        let verify = |receipt: &ReviewedCorrespondence| {
            let reference = store_blob(temp.path(), &serde_json::to_vec(receipt).unwrap());
            validate_correspondence(&context, source, &source_digest, &reference)
        };
        assert!(
            verify(&receipt)
                .unwrap_err()
                .contains("projected Boolean-only")
        );
        let mut exception = ReviewedBooleanDomain {
            schema_version: 1,
            state: "confirmed_genuine_boolean_domain".into(),
            binding: serde_json::from_value(serde_json::to_value(&receipt.binding).unwrap())
                .unwrap(),
            domain_evidence_sha256: store_blob(
                temp.path(),
                b"synthetic genuine boolean-domain evidence",
            ),
            conclusion: "Independently reviewed fixture actual business domain".into(),
        };
        receipt.boolean_domain_exception_sha256 = Some(store_blob(
            temp.path(),
            &serde_json::to_vec(&exception).unwrap(),
        ));
        assert!(verify(&receipt).is_ok());
        exception.binding.production_obligation_id = "different_business_obligation".into();
        receipt.boolean_domain_exception_sha256 = Some(store_blob(
            temp.path(),
            &serde_json::to_vec(&exception).unwrap(),
        ));
        assert!(verify(&receipt).is_err());
        exception.binding.production_obligation_id =
            receipt.binding.production_obligation_id.clone();
        exception.state = "pending".into();
        receipt.boolean_domain_exception_sha256 = Some(store_blob(
            temp.path(),
            &serde_json::to_vec(&exception).unwrap(),
        ));
        assert!(verify(&receipt).is_err());
        exception.state = "confirmed_genuine_boolean_domain".into();
        receipt.boolean_domain_exception_sha256 = Some(store_blob(
            temp.path(),
            &serde_json::to_vec(&exception).unwrap(),
        ));
        fs::remove_file(temp.path().join(&exception.domain_evidence_sha256[7..])).unwrap();
        assert!(verify(&receipt).is_err());
    }

    #[test]
    fn exact_current_pending_ledger_still_fails_real_admission() {
        let repo = tempfile::tempdir().unwrap();
        let external = tempfile::tempdir().unwrap();
        let proof = "crates/fixture/tests/formal/rule.rs";
        let path = repo.path().join(proof);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, r#"verus! { fn accepted(id: u64) -> (result: bool) ensures result == (id == 42) { id == 42 }
#[cfg(cockpit_verus_negative)] fn reject_wrong() { assert(accepted(9)); } }"#).unwrap();
        let registry_bytes = serde_json::to_vec(&serde_json::json!([{"key":"rule","root":proof,"positive":"rule::accepted","negative":"rule::reject_wrong","assertion":"assert(accepted(9))","inputs":[],"phases":[{"name":"positive","cfg":null,"positive":"rule::accepted","negative":"rule::reject_wrong","assertion":"assert(accepted(9))"},{"name":"negative","cfg":"cockpit_verus_negative","positive":"rule::accepted","negative":"rule::reject_wrong","assertion":"assert(accepted(9))"}]}])).unwrap();
        let registry = external.path().join("registry.json");
        fs::write(&registry, &registry_bytes).unwrap();
        let snapshot = snapshot_review(repo.path(), &registry_bytes).unwrap();
        let bytes = serde_json::to_vec(&snapshot).unwrap();
        let baseline_digest = digest(&bytes);
        let baseline = external.path().join("baseline.json");
        fs::write(&baseline, &bytes).unwrap();
        let ledger = external.path().join("ledger");
        let evidence = external.path().join("evidence");
        let coverage = external.path().join("coverage.json");
        fs::create_dir(&ledger).unwrap();
        fs::create_dir(&evidence).unwrap();
        fs::write(&coverage, "{}").unwrap();
        let records = object_bindings(&snapshot).unwrap().into_iter().map(|(id, input)| {
            let mut record = serde_json::json!({"id":id,"inputBinding":input,"conclusion":{"state":"initial_source_review_pending_acceptance","solverReceipt":null,"independentAcceptanceReceipt":null}});
            record["recordDigest"] = serde_json::json!(digest(&serde_json::to_vec(&record).unwrap()));
            record
        }).collect::<Vec<_>>();
        let ledger_bytes = serde_json::to_vec(&serde_json::json!({"schemaVersion":1,"baselineCommit":"a".repeat(40),"reviewBindingSha256":baseline_digest,"scope":"fixture","records":records})).unwrap();
        fs::write(ledger.join("fixture.json"), &ledger_bytes).unwrap();
        let ledger_digest = digest(
            &serde_json::to_vec(&BTreeMap::from([("fixture.json", digest(&ledger_bytes))]))
                .unwrap(),
        );
        let coverage_digest = digest(b"{}");
        let error = admit(AdmissionInputs {
            repository: repo.path(),
            registry: &registry,
            baseline: &baseline,
            baseline_digest: &baseline_digest,
            ledger: &ledger,
            ledger_digest: &ledger_digest,
            evidence: &evidence,
            coverage: &coverage,
            coverage_digest: &coverage_digest,
        })
        .unwrap_err();
        assert!(
            error.contains("independent acceptance missing for 2 of 2 current objects"),
            "{error}"
        );
    }

    #[test]
    fn nonformal_coverage_requires_bound_content_addressed_witness() {
        let temp = tempfile::tempdir().unwrap();
        let path = "crates/example/src/physical.rs";
        let source_digest = digest(b"physical");
        let baseline = digest(b"baseline");
        let sources = BTreeMap::from([(path.into(), source_digest.clone())]);
        let formal = BTreeMap::new();
        let context = CoverageContext {
            baseline_digest: &baseline,
            sources: &sources,
            source_units: &sources
                .keys()
                .map(|path| (path.clone(), fixture_units()))
                .collect(),
            formal_references: &formal,
            evidence: temp.path(),
        };
        let witness_evidence = b"native test raw fixture (synthetic test only)";
        let witness_digest = digest(witness_evidence);
        fs::write(temp.path().join(&witness_digest[7..]), witness_evidence).unwrap();
        let receipt = serde_json::json!({ "schemaVersion": 2, "state": "independently_reviewed", "reviewBindingSha256": baseline, "sourcePath": path, "sourceSha256": source_digest, "productionObligationId": "physical_check", "classification": "physical_witness", "witnessEvidenceSha256": witness_digest, "conclusion": "Reviewed fixture physical witness" });
        let receipt_bytes = serde_json::to_vec(&receipt).unwrap();
        let receipt_digest = digest(&receipt_bytes);
        fs::write(temp.path().join(&receipt_digest[7..]), &receipt_bytes).unwrap();
        let mut coverage = SourceCoverage {
            schema_version: 3,
            scope: "repository_rust_sources_v1".into(),
            review_binding_sha256: baseline.clone(),
            sources: BTreeMap::from([(
                path.into(),
                CoverageRecord {
                    source_sha256: source_digest.clone(),
                    obligation_inventory_sha256: inventory_receipt(
                        temp.path(),
                        &baseline,
                        path,
                        &source_digest,
                        BTreeMap::from([(
                            "physical_check".into(),
                            Classification::PhysicalWitness,
                        )]),
                    ),
                    obligations: BTreeMap::from([(
                        "physical_check".into(),
                        ObligationCoverage {
                            classification: Classification::PhysicalWitness,
                            witness_references: vec![receipt_digest.clone()],
                            rationale: "Reviewed physical test observation".into(),
                        },
                    )]),
                },
            )]),
        };
        let verify = |value: &SourceCoverage| {
            let bytes = serde_json::to_vec(value).unwrap();
            validate_coverage(&bytes, &digest(&bytes), &context)
        };
        assert_eq!(verify(&coverage).unwrap(), 1);
        obligation_mut(&mut coverage, path, "physical_check").classification =
            Classification::TcbStructuralWitness;
        assert!(verify(&coverage).is_err());
        obligation_mut(&mut coverage, path, "physical_check").classification =
            Classification::PhysicalWitness;
        fs::remove_file(temp.path().join(&witness_digest[7..])).unwrap();
        assert!(verify(&coverage).is_err());
    }
}
