use super::*;

#[path = "source_mentions.rs"]
mod source_mentions;
#[path = "source_units.rs"]
pub(crate) mod source_units;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Registration {
    key: String,
    root: String,
    positive: String,
    negative: String,
    assertion: String,
    inputs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    phases: Vec<RegisteredPhase>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RegisteredPhase {
    name: String,
    cfg: Option<String>,
    positive: String,
    negative: String,
    assertion: String,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReviewBinding {
    proof: ProofBaseline,
    registrations: BTreeMap<String, Registration>,
    source_digests: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    discovered_sources: BTreeMap<String, BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    production_source_digests: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_census_scope: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    proof_input_shapes: BTreeMap<String, super::formal_proof_inventory::ProofInputShape>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_units: Option<source_units::SourceUnitInventory>,
}

const REPOSITORY_RUST_CENSUS: &str = "repository_rust_sources_v1";

impl ReviewBinding {
    pub(crate) fn proof_baseline(&self) -> &ProofBaseline {
        &self.proof
    }

    pub(crate) fn proof_input_shapes(
        &self,
    ) -> &BTreeMap<String, super::formal_proof_inventory::ProofInputShape> {
        &self.proof_input_shapes
    }

    pub(crate) fn census_sources(&self) -> Result<&BTreeMap<String, String>, String> {
        if self.source_census_scope.as_deref() != Some(REPOSITORY_RUST_CENSUS) {
            return Err("strict review requires complete repository Rust source inventory; historical or partial binding unavailable".into());
        }
        self.production_source_digests
            .as_ref()
            .filter(|sources| !sources.is_empty())
            .ok_or_else(|| "missing complete repository Rust source inventory".into())
    }

    pub(crate) fn source_units(&self) -> Result<&source_units::SourceUnitInventory, String> {
        self.source_units
            .as_ref()
            .filter(|units| {
                self.census_sources()
                    .is_ok_and(|sources| sources.keys().eq(units.keys()))
                    && units.values().all(|units| !units.is_empty())
            })
            .ok_or_else(|| "missing exact mechanical Rust source unit inventory".into())
    }

    pub(crate) fn production_census_report(&self) -> Result<serde_json::Value, String> {
        let digests = self.census_sources()?;
        let unbound: Vec<_> = digests
            .keys()
            .filter(|path| {
                !self.source_digests.contains_key(*path)
                    && !self.proof.roots.contains_key(*path)
                    && !self
                        .discovered_sources
                        .values()
                        .any(|sources| sources.contains_key(*path))
            })
            .collect();
        let boolean_only: Vec<_> = self
            .proof_input_shapes
            .iter()
            .filter(|(_, shape)| shape.kind == ProofKind::Positive && shape.projected_boolean_only)
            .map(|(id, _)| id)
            .collect();
        Ok(serde_json::json!({
            "sourceCount": digests.len(),
            "sourceCensusScope": self.source_census_scope,
            "repositoryRustSourcePaths": digests.keys().collect::<Vec<_>>(),
            "unboundSourcePaths": unbound,
            "classification": "pending",
            "strictCandidateReview": "notEvaluated",
            "fileMembershipProvesBusinessCoverage": false,
            "sourceUnits": self.source_units()?,
            "sourceUnitCount": self.source_units()?.values().map(BTreeMap::len).sum::<usize>(),
            "groupedSourceMemberCount": self.source_units()?.values().flat_map(BTreeMap::values).map(source_units::SourceUnit::grouped_members).sum::<usize>(),
            "groupedOpaqueSourceMemberCount": self.source_units()?.values().flat_map(BTreeMap::values).map(source_units::SourceUnit::grouped_opaque_members).sum::<usize>(),
            "mechanicalUnitsProveSemanticCompleteness": false,
            "proofInputShapes": self.proof_input_shapes,
            "booleanOnlyPositiveCandidates": boolean_only,
            "proofInputShapeClassification": "syntacticOnlyPendingIndependentReview",
        }))
    }
}

fn digest_source(root: &Path, relative: &str) -> Result<String, String> {
    if relative.contains(['\\', ':', '\0'])
        || relative
            .split('/')
            .any(|part| matches!(part, "" | "." | ".."))
    {
        return Err(format!("invalid registered source path: {relative}"));
    }
    let file = root.join(relative);
    let meta = fs::symlink_metadata(&file).map_err(|error| format!("{relative}: {error}"))?;
    if !meta.is_file() || file.canonicalize().map_err(|error| error.to_string())? != file {
        return Err(format!(
            "nonregular or aliased registered source: {relative}"
        ));
    }
    Ok(format!(
        "sha256:{:x}",
        Sha256::digest(fs::read(file).map_err(|error| format!("{relative}: {error}"))?)
    ))
}

fn registered_object(root: &str, qualified: &str) -> Result<String, String> {
    let stem = Path::new(root)
        .file_stem()
        .and_then(|value| value.to_str())
        .ok_or("invalid root stem")?;
    qualified
        .strip_prefix(stem)
        .and_then(|name| name.strip_prefix("::"))
        .filter(|name| !name.is_empty() && !name.contains("::"))
        .map(str::to_owned)
        .ok_or_else(|| format!("invalid registered proof object: {qualified}"))
}

fn exact_registered_phases(
    entry: &Registration,
    root: &RootBinding,
    source: &str,
) -> Result<(), String> {
    let mut expected = super::formal_proof_inventory::negative_cases(source)?
        .into_iter()
        .collect::<BTreeMap<_, _>>();
    let mut names = std::collections::BTreeSet::new();
    let mut positive_found = false;
    for phase in &entry.phases {
        if phase.name.is_empty() || phase.assertion.is_empty() || !names.insert(&phase.name) {
            return Err(format!("invalid phase registration: {}", entry.root));
        }
        let positive = registered_object(&entry.root, &phase.positive)?;
        let negative = registered_object(&entry.root, &phase.negative)?;
        if root.objects.get(&positive) != Some(&ProofKind::Positive)
            || root.objects.get(&negative) != Some(&ProofKind::Counterexample)
        {
            return Err(format!(
                "invalid phase proof object: {}: {}",
                entry.root, phase.name
            ));
        }
        if let Some(cfg) = &phase.cfg {
            if expected.remove(cfg).as_deref() != Some(negative.as_str()) {
                return Err(format!(
                    "unexpected or mismatched negative phase: {}: {cfg}",
                    entry.root
                ));
            }
            super::formal_proof_inventory::exact_registered_assertion(
                source,
                cfg,
                &phase.negative,
                &phase.assertion,
            )
            .map_err(|error| {
                format!(
                    "negative assertion not exact in registered phase: {}: {cfg}: {error}",
                    entry.root
                )
            })?;
        } else {
            if positive_found
                || phase.name != "positive"
                || phase.positive != entry.positive
                || phase.negative != entry.negative
                || phase.assertion != entry.assertion
            {
                return Err(format!("unexpected positive phase: {}", entry.root));
            }
            positive_found = true;
        }
    }
    if !positive_found || !expected.is_empty() {
        return Err(format!(
            "missing exact proof phase registration: {}: {:?}",
            entry.root, expected
        ));
    }
    Ok(())
}

pub(crate) fn snapshot_review(root: &Path, registry: &[u8]) -> Result<ReviewBinding, String> {
    let root = root.canonicalize().map_err(|error| error.to_string())?;
    cockpit_protocol::strict_json::reject_duplicate_json_keys(registry)?;
    let entries: Vec<Registration> =
        serde_json::from_slice(registry).map_err(|error| error.to_string())?;
    let proof = snapshot(&root)?;
    let mut registrations = BTreeMap::new();
    let mut keys = std::collections::BTreeSet::new();
    let mut source_digests = BTreeMap::new();
    let mut proof_input_shapes = BTreeMap::new();
    for entry in entries {
        let registered_root = proof
            .roots
            .get(&entry.root)
            .ok_or_else(|| format!("unknown registered proof root: {}", entry.root))?;
        if entry.key.is_empty() || !keys.insert(entry.key.clone()) || entry.assertion.is_empty() {
            return Err(format!(
                "duplicate or incomplete proof registration: {}",
                entry.root
            ));
        }
        let proof_bytes = fs::read(root.join(&entry.root)).map_err(|error| error.to_string())?;
        let proof_source = std::str::from_utf8(&proof_bytes).map_err(|error| error.to_string())?;
        let exact =
            super::formal_proof_inventory::exact_positive_symbols(&entry.root, proof_source)?;
        exact_registered_phases(&entry, registered_root, proof_source)?;
        let (shapes, shared_rules) = super::review_root(&root, &entry.root, proof_source)?;
        if shared_rules != registered_root.shared_rules {
            return Err(format!(
                "inconsistent transitive proof dependency census: {}",
                entry.root
            ));
        }
        if !shapes
            .iter()
            .map(|(name, shape)| (name, shape.kind))
            .eq(registered_root
                .objects
                .iter()
                .map(|(name, kind)| (name, *kind)))
        {
            return Err(format!(
                "inconsistent proof object input census: {}",
                entry.root
            ));
        }
        for (name, shape) in shapes {
            proof_input_shapes.insert(format!("{}::{name}", entry.root), shape);
        }
        if !exact.contains(&entry.positive) {
            return Err(format!("unregistered positive object: {}", entry.positive));
        }
        let positive = registered_object(&entry.root, &entry.positive)?;
        let negative = registered_object(&entry.root, &entry.negative)?;
        if registered_root.objects.get(&positive) != Some(&ProofKind::Positive)
            || registered_root.objects.get(&negative) != Some(&ProofKind::Counterexample)
        {
            return Err(format!(
                "registered proof object kind mismatch: {}",
                entry.root
            ));
        }
        let inputs: std::collections::BTreeSet<_> = entry.inputs.iter().collect();
        if inputs.len() != entry.inputs.len()
            || registered_root
                .shared_rules
                .keys()
                .any(|rule| !inputs.contains(rule))
        {
            return Err(format!(
                "duplicate or unregistered shared input: {}",
                entry.root
            ));
        }
        for input in &entry.inputs {
            if !source_digests.contains_key(input) {
                source_digests.insert(input.clone(), digest_source(&root, input)?);
            }
        }
        let relative = entry.root.clone();
        if registrations.insert(relative.clone(), entry).is_some() {
            return Err(format!("duplicate root registration: {relative}"));
        }
    }
    if registrations.is_empty() || !proof.roots.keys().eq(registrations.keys()) {
        return Err("formal registration inventory does not match proof roots".into());
    }
    let census = source_mentions::census(&root, &proof, &registrations)?;
    for (path, digest) in &census.digests {
        if source_digests
            .get(path)
            .is_some_and(|registered| registered != digest)
        {
            return Err(format!(
                "inconsistent production source during review: {path}"
            ));
        }
    }
    let source_units = source_units::inventory(&root, &census.digests)?;
    Ok(ReviewBinding {
        proof,
        registrations,
        source_digests,
        discovered_sources: census.discovered,
        production_source_digests: Some(census.digests),
        source_census_scope: Some(REPOSITORY_RUST_CENSUS.into()),
        proof_input_shapes,
        source_units: Some(source_units),
    })
}

pub(crate) fn decode_review(bytes: &[u8], expected_digest: &str) -> Result<ReviewBinding, String> {
    if format!("sha256:{:x}", Sha256::digest(bytes)) != expected_digest {
        return Err("trusted proof review binding digest mismatch".into());
    }
    cockpit_protocol::strict_json::reject_duplicate_json_keys(bytes)?;
    let binding: ReviewBinding =
        serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    if binding.registrations.is_empty()
        || !binding.proof.roots.keys().eq(binding.registrations.keys())
    {
        return Err("incomplete trusted proof review binding".into());
    }
    Ok(binding)
}

pub(crate) fn compare_review(
    trusted: &ReviewBinding,
    candidate: &ReviewBinding,
) -> Result<(), String> {
    compare_baseline(&trusted.proof, &candidate.proof)?;
    let trusted_sources = trusted.census_sources()?;
    let candidate_sources = candidate.census_sources()?;
    let mut findings = Vec::new();
    let trusted_units = trusted.source_units()?;
    let candidate_units = candidate.source_units()?;
    for path in trusted_units
        .keys()
        .chain(candidate_units.keys())
        .collect::<std::collections::BTreeSet<_>>()
    {
        if trusted_units.get(path) != candidate_units.get(path) {
            findings.push(format!(
                "changed or missing mechanical Rust declaration units: {path}"
            ));
        }
    }
    for (path, digest) in trusted_sources {
        if candidate_sources.get(path) != Some(digest) {
            findings.push(format!("changed or missing repository Rust source: {path}"));
        }
    }
    for path in candidate_sources.keys() {
        if !trusted_sources.contains_key(path) {
            findings.push(format!("unapproved repository Rust source: {path}"));
        }
    }
    for (path, entry) in &trusted.registrations {
        if candidate.registrations.get(path) != Some(entry) {
            findings.push(format!("changed proof registration: {path}"));
        }
    }
    for path in candidate.registrations.keys() {
        if !trusted.registrations.contains_key(path) {
            findings.push(format!("unapproved proof registration: {path}"));
        }
    }
    for (path, digest) in &trusted.source_digests {
        if candidate.source_digests.get(path) != Some(digest) {
            findings.push(format!("changed or missing registered producer: {path}"));
        }
    }
    for path in candidate.source_digests.keys() {
        if !trusted.source_digests.contains_key(path) {
            findings.push(format!("unapproved registered producer: {path}"));
        }
    }
    for (root, paths) in &trusted.discovered_sources {
        for (path, digest) in paths {
            if candidate
                .discovered_sources
                .get(root)
                .and_then(|paths| paths.get(path))
                != Some(digest)
            {
                findings.push(format!(
                    "changed or missing discovered producer: {root}: {path}"
                ));
            }
        }
    }
    for (root, paths) in &candidate.discovered_sources {
        for (path, digest) in paths {
            if trusted
                .discovered_sources
                .get(root)
                .and_then(|paths| paths.get(path))
                != Some(digest)
            {
                findings.push(format!(
                    "new or modified unregistered source mention: {root}: {path}"
                ));
            }
        }
    }
    if findings.is_empty() {
        Ok(())
    } else {
        Err(findings.join("\n"))
    }
}

fn registered_sources<'a>(
    binding: &'a ReviewBinding,
    registration: &'a Registration,
) -> Result<BTreeMap<&'a String, &'a String>, String> {
    registration
        .inputs
        .iter()
        .map(|input| {
            binding
                .source_digests
                .get(input)
                .map(|digest| (input, digest))
                .ok_or_else(|| "missing registered source digest".into())
        })
        .collect()
}

pub(crate) fn driver_bindings(
    binding: &ReviewBinding,
) -> Result<BTreeMap<String, super::review_ledger::DriverRootBinding>, String> {
    use super::review_ledger::DriverRootBinding;
    let mut expected = BTreeMap::new();
    for (path, root) in &binding.proof.roots {
        let registration = binding
            .registrations
            .get(path)
            .ok_or("missing registered proof root")?;
        let mut sources = root.shared_rules.clone();
        sources.insert(path.clone(), root.digest.clone());
        let registered = registered_sources(binding, registration)?;
        for (source, digest) in registered {
            if sources
                .insert(source.clone(), digest.clone())
                .is_some_and(|exact| exact != *digest)
            {
                return Err(format!("inconsistent registered source: {source}"));
            }
        }
        if let Some(discovered) = binding.discovered_sources.get(path) {
            for (source, digest) in discovered {
                if sources
                    .insert(source.clone(), digest.clone())
                    .is_some_and(|exact| exact != *digest)
                {
                    return Err(format!("inconsistent discovered source: {source}"));
                }
            }
        }
        let negative_phases = registration
            .phases
            .iter()
            .filter_map(|phase| {
                phase.cfg.as_ref().map(|cfg| {
                    (
                        phase.negative.clone(),
                        (phase.name.clone(), cfg.clone(), phase.assertion.clone()),
                    )
                })
            })
            .collect();
        let stem = Path::new(path)
            .file_stem()
            .and_then(|value| value.to_str())
            .ok_or("invalid proof root symbol")?;
        let positive_symbols = root
            .objects
            .iter()
            .filter(|(name, kind)| !name.contains("::") && **kind != ProofKind::Counterexample)
            .map(|(name, _)| format!("{stem}::{name}"))
            .collect();
        expected.insert(
            path.clone(),
            DriverRootBinding {
                sources,
                negative_phases,
                positive_symbols,
            },
        );
    }
    Ok(expected)
}

pub(crate) fn object_bindings(binding: &ReviewBinding) -> Result<BTreeMap<String, String>, String> {
    let mut objects = BTreeMap::new();
    for (path, root) in &binding.proof.roots {
        let registration = binding
            .registrations
            .get(path)
            .ok_or("missing registered proof root")?;
        let inputs = registered_sources(binding, registration)?;
        for (name, kind) in &root.objects {
            let id = format!("{path}::{name}");
            let mut record = serde_json::json!({
                "object": id,
                "kind": kind,
                "rootDigest": root.digest,
                "sharedRules": root.shared_rules,
                "registration": registration,
                "registeredSources": inputs,
            });
            if name.contains("::") {
                let shape = binding
                    .proof_input_shapes
                    .get(&id)
                    .ok_or("missing helper review input shape")?;
                let source = shape
                    .review_source
                    .as_ref()
                    .ok_or("missing exact helper review source")?;
                let source_digest = if source == path {
                    &root.digest
                } else {
                    root.shared_rules
                        .get(source)
                        .ok_or("unbound helper source file")?
                };
                record["reviewSource"] = serde_json::json!({"path":source, "digest":source_digest, "wholeRootPhaseOnly":true});
            }
            if let Some(discovered) = binding.discovered_sources.get(path) {
                record["discoveredSources"] =
                    serde_json::to_value(discovered).map_err(|error| error.to_string())?;
            }
            let bytes = serde_json::to_vec(&record).map_err(|error| error.to_string())?;
            objects.insert(id, format!("sha256:{:x}", Sha256::digest(bytes)));
        }
    }
    Ok(objects)
}

#[cfg(test)]
mod tests {
    use super::*;
    const ROOT: &str = "crates/fixture/tests/formal/rule.rs";
    const RULE: &str = "crates/fixture/src/rule.rs";
    const PRODUCER: &str = "crates/fixture/src/producer.rs";
    const PROOF: &str = r#"#[path = "../../src/rule.rs"] mod rule;
verus! { fn accepted(id: u64) -> (result: bool) ensures result == (id == 42) { id == 42 }
#[cfg(cockpit_verus_negative)] fn reject_wrong() { assert(accepted(9)); } }"#;

    fn fixture() -> tempfile::TempDir {
        let repo = tempfile::tempdir().unwrap();
        for (path, contents) in [
            (ROOT, PROOF),
            (RULE, "macro_rules! accept { ($id:expr) => { $id == 42 }; }"),
            (PRODUCER, "fn evaluate() -> bool { accept!(42) }"),
        ] {
            let file = repo.path().join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, contents).unwrap();
        }
        repo
    }

    fn registry(inputs: &[&str]) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!([{"key":"rule","root":ROOT,"positive":"rule::accepted","negative":"rule::reject_wrong","assertion":"assert(accepted(9))","inputs":inputs,"phases":[{"name":"positive","cfg":null,"positive":"rule::accepted","negative":"rule::reject_wrong","assertion":"assert(accepted(9))"},{"name":"negative","cfg":"cockpit_verus_negative","positive":"rule::accepted","negative":"rule::reject_wrong","assertion":"assert(accepted(9))"}]}])).unwrap()
    }

    #[test]
    fn registered_negative_requires_assertion_in_actual_function_not_same_cfg_macro() {
        let repo = fixture();
        let helper =
            "#[cfg(cockpit_verus_negative)] macro_rules! helper { () => { assert(accepted(9)); } }";
        let registry = registry(&[RULE, PRODUCER]);
        fs::write(repo.path().join(ROOT), format!("{helper}\n{PROOF}")).unwrap();
        assert!(snapshot_review(repo.path(), &registry).is_ok());
        let missing = PROOF.replace("assert(accepted(9))", "assert(accepted(42))");
        fs::write(repo.path().join(ROOT), format!("{helper}\n{missing}")).unwrap();
        assert!(
            snapshot_review(repo.path(), &registry)
                .unwrap_err()
                .contains("negative assertion not exact")
        );
    }

    #[test]
    fn helper_objects_require_exact_transitive_source_and_whole_root_solver_binding() {
        const HELPER: &str = "crates/fixture/src/formal_helper.rs";
        const NESTED: &str = "crates/fixture/src/formal_nested.rs";
        let repo = fixture();
        fs::write(
            repo.path().join(ROOT),
            format!("#[path = \"../../src/formal_helper.rs\"] mod helper; {PROOF}"),
        )
        .unwrap();
        fs::write(
            repo.path().join(HELPER),
            r#"#[path = "formal_nested.rs"] mod nested;
            verus! { struct Model { value: u64 } impl Model {
                fn value(&self) -> (out: u64) ensures out == self.value, { self.value }
            } }"#,
        )
        .unwrap();
        fs::write(
            repo.path().join(NESTED),
            "verus! { spec fn predicate(value: u64) -> bool { value == 42 } }",
        )
        .unwrap();
        assert!(snapshot_review(repo.path(), &registry(&[RULE, PRODUCER, HELPER])).is_err());
        let registry = registry(&[RULE, PRODUCER, HELPER, NESTED]);
        let before = snapshot_review(repo.path(), &registry).unwrap();
        let method = format!("{ROOT}::helper::Model::value");
        let nested = format!("{ROOT}::helper::nested::predicate");
        let first = object_bindings(&before).unwrap();
        assert!(first.contains_key(&method) && first.contains_key(&nested));
        assert_eq!(
            before.proof_input_shapes[&method].review_source.as_deref(),
            Some(HELPER)
        );
        assert_eq!(
            before.proof_input_shapes[&nested].review_source.as_deref(),
            Some(NESTED)
        );
        let drivers = driver_bindings(&before).unwrap();
        assert_eq!(
            drivers[ROOT].positive_symbols,
            std::collections::BTreeSet::from(["rule::accepted".into()])
        );
        assert_eq!(
            &drivers[ROOT].sources[NESTED],
            &before.proof.roots[ROOT].shared_rules[NESTED]
        );
        fs::write(
            repo.path().join(NESTED),
            "verus! { spec fn predicate(value: u64) -> bool { value >= 0 } }",
        )
        .unwrap();
        let changed = object_bindings(&snapshot_review(repo.path(), &registry).unwrap()).unwrap();
        assert_ne!(first[&nested], changed[&nested]);
        assert_ne!(first[&method], changed[&method]);
    }

    #[test]
    fn actual_snapshot_detects_a_new_symbol_and_refuses_unparseable_rust_in_existing_file() {
        let repo = fixture();
        let registry = registry(&[RULE, PRODUCER]);
        let baseline = snapshot_review(repo.path(), &registry).unwrap();
        fs::write(
            repo.path().join(PRODUCER),
            "fn evaluate() -> bool { accept!(42) } fn omitted() {}",
        )
        .unwrap();
        let updated = snapshot_review(repo.path(), &registry).unwrap();
        assert!(
            updated.source_units().unwrap()[PRODUCER]
                .values()
                .any(|unit| { unit.kind == "function" && unit.label == "omitted" })
        );
        assert!(
            compare_review(&baseline, &updated)
                .unwrap_err()
                .contains("changed or missing mechanical Rust declaration units")
        );
        fs::write(
            repo.path().join(PRODUCER),
            "fn evaluate() -> bool { accept!(42) } fn broken() -> {}",
        )
        .unwrap();
        assert!(
            snapshot_review(repo.path(), &registry)
                .unwrap_err()
                .contains("cannot inventory Rust declarations")
        );
    }

    #[test]
    fn review_object_binding_tracks_production_inputs_and_ignores_unrelated_files() {
        let repo = fixture();
        let registry = registry(&[RULE, PRODUCER]);
        let first = object_bindings(&snapshot_review(repo.path(), &registry).unwrap()).unwrap();
        assert_eq!(first.len(), 2);
        fs::write(repo.path().join("unrelated.txt"), "independent").unwrap();
        let second = object_bindings(&snapshot_review(repo.path(), &registry).unwrap()).unwrap();
        assert_eq!(first, second);
        fs::write(
            repo.path().join(PRODUCER),
            "fn evaluate() -> bool { false }",
        )
        .unwrap();
        let third = object_bindings(&snapshot_review(repo.path(), &registry).unwrap()).unwrap();
        assert_ne!(first, third);
        assert!(first.keys().eq(third.keys()));
        assert!(
            first
                .iter()
                .all(|(id, digest)| third.get(id) != Some(digest))
        );
    }

    #[test]
    fn actual_driver_binding_contains_registered_discovered_sources_and_exact_phases() {
        let repo = fixture();
        let registry = registry(&[RULE, PRODUCER]);
        let consumer = "crates/fixture/src/consumer.rs";
        fs::write(
            repo.path().join(consumer),
            "use crate::rule::accept as renamed; fn another() -> bool { renamed!(42) }",
        )
        .unwrap();
        let snapshot = snapshot_review(repo.path(), &registry).unwrap();
        let drivers = driver_bindings(&snapshot).unwrap();
        let root = &drivers[ROOT];
        for path in [ROOT, RULE, PRODUCER, consumer] {
            assert_eq!(
                root.sources.get(path),
                Some(&digest_source(&repo.path().canonicalize().unwrap(), path).unwrap())
            );
        }
        assert_eq!(
            root.positive_symbols,
            std::collections::BTreeSet::from(["rule::accepted".into()])
        );
        assert_eq!(
            root.negative_phases.get("rule::reject_wrong"),
            Some(&(
                "negative".into(),
                "cockpit_verus_negative".into(),
                "assert(accepted(9))".into()
            ))
        );
    }

    #[test]
    fn new_unregistered_macro_consumer_invalidates_bound_objects() {
        let repo = fixture();
        let registry = registry(&[RULE, PRODUCER]);
        let accepted = snapshot_review(repo.path(), &registry).unwrap();
        let first = object_bindings(&accepted).unwrap();
        fs::write(
            repo.path().join("crates/fixture/src/unrelated.rs"),
            "fn other() -> bool { true }",
        )
        .unwrap();
        let unaffected = snapshot_review(repo.path(), &registry).unwrap();
        assert_eq!(first, object_bindings(&unaffected).unwrap());
        let new_consumer = "crates/fixture/src/new_consumer.rs";
        fs::write(
            repo.path().join(new_consumer),
            "use crate::rule::accept as renamed; fn new_call() -> bool { renamed!(42) }",
        )
        .unwrap();
        let changed = snapshot_review(repo.path(), &registry).unwrap();
        assert!(
            compare_review(&accepted, &changed)
                .unwrap_err()
                .contains(new_consumer)
        );
        assert_ne!(first, object_bindings(&changed).unwrap());
    }

    #[test]
    fn strict_review_refuses_added_changed_or_removed_unregistered_business_source() {
        let repo = fixture();
        let registry = registry(&[RULE, PRODUCER]);
        let baseline = snapshot_review(repo.path(), &registry).unwrap();
        let independent = "crates/fixture/src/unregistered.rs";
        fs::write(
            repo.path().join(independent),
            "fn other_policy() -> bool { true }",
        )
        .unwrap();
        let added = snapshot_review(repo.path(), &registry).unwrap();
        let report = added.production_census_report().unwrap();
        assert_eq!(
            report["unboundSourcePaths"],
            serde_json::json!([independent])
        );
        assert_eq!(report["classification"], "pending");
        assert_eq!(report["strictCandidateReview"], "notEvaluated");
        assert_eq!(report["fileMembershipProvesBusinessCoverage"], false);
        assert_eq!(
            object_bindings(&baseline).unwrap(),
            object_bindings(&added).unwrap()
        );
        assert!(
            compare_review(&baseline, &added)
                .unwrap_err()
                .contains(independent)
        );

        fs::write(
            repo.path().join(independent),
            "fn other_policy() -> bool { false }",
        )
        .unwrap();
        let changed = snapshot_review(repo.path(), &registry).unwrap();
        assert_eq!(
            object_bindings(&added).unwrap(),
            object_bindings(&changed).unwrap()
        );
        assert!(
            compare_review(&added, &changed)
                .unwrap_err()
                .contains(independent)
        );

        fs::remove_file(repo.path().join(independent)).unwrap();
        let removed = snapshot_review(repo.path(), &registry).unwrap();
        assert!(
            compare_review(&changed, &removed)
                .unwrap_err()
                .contains(independent)
        );
        fs::write(repo.path().join("unrelated.txt"), "not Rust").unwrap();
        assert!(
            compare_review(&baseline, &snapshot_review(repo.path(), &registry).unwrap()).is_ok()
        );
    }

    #[test]
    fn strict_review_detects_unregistered_build_and_ci_rust_sources() {
        let repo = fixture();
        let registry = registry(&[RULE, PRODUCER]);
        let baseline = snapshot_review(repo.path(), &registry).unwrap();
        let build = "crates/fixture/build.rs";
        let ci = "tests/ci/helper.rs";
        fs::write(repo.path().join(build), "fn main() {}").unwrap();
        fs::create_dir_all(repo.path().join("tests/ci")).unwrap();
        fs::write(
            repo.path().join(ci),
            "fn independent_ci_rule() -> bool { false }",
        )
        .unwrap();
        let changed = snapshot_review(repo.path(), &registry).unwrap();
        let error = compare_review(&baseline, &changed).unwrap_err();
        assert!(error.contains(build));
        assert!(error.contains(ci));
    }

    #[test]
    fn strict_review_detects_case_insensitive_rust_suffix() {
        let repo = fixture();
        let registry = registry(&[RULE, PRODUCER]);
        let baseline = snapshot_review(repo.path(), &registry).unwrap();
        let source = "crates/fixture/src/other.RS";
        fs::write(
            repo.path().join(source),
            "fn other_policy() -> bool { true }",
        )
        .unwrap();
        let changed = snapshot_review(repo.path(), &registry).unwrap();
        assert!(
            compare_review(&baseline, &changed)
                .unwrap_err()
                .contains(source)
        );
    }

    #[test]
    fn strict_repository_census_detects_unregistered_tests_and_custom_targets() {
        let repo = fixture();
        let registry = registry(&[RULE, PRODUCER]);
        let baseline = snapshot_review(repo.path(), &registry).unwrap();
        let test = "crates/fixture/tests/ordinary.rs";
        let custom = "custom/entrypoint.RS";
        fs::create_dir_all(repo.path().join("custom")).unwrap();
        fs::write(repo.path().join(test), "fn test_policy() { accept!(42); }").unwrap();
        fs::write(repo.path().join(custom), "fn custom_main() {}").unwrap();
        let added = snapshot_review(repo.path(), &registry).unwrap();
        assert_eq!(
            object_bindings(&baseline).unwrap(),
            object_bindings(&added).unwrap()
        );
        let error = compare_review(&baseline, &added).unwrap_err();
        assert!(error.contains(test));
        assert!(error.contains(custom));

        fs::write(
            repo.path().join(test),
            "fn test_policy() { accept!(false); }",
        )
        .unwrap();
        fs::remove_file(repo.path().join(custom)).unwrap();
        let changed = snapshot_review(repo.path(), &registry).unwrap();
        let error = compare_review(&added, &changed).unwrap_err();
        assert!(error.contains(test));
        assert!(error.contains(custom));
    }

    #[test]
    fn ordinary_source_directory_named_target_cannot_hide_a_rust_source() {
        let repo = fixture();
        let registry = registry(&[RULE, PRODUCER]);
        let baseline = snapshot_review(repo.path(), &registry).unwrap();
        let source = "crates/fixture/src/target/rule.rs";
        fs::create_dir_all(repo.path().join("crates/fixture/src/target")).unwrap();
        fs::write(repo.path().join(source), "fn independent() {}").unwrap();
        let added = snapshot_review(repo.path(), &registry).unwrap();
        assert!(
            compare_review(&baseline, &added)
                .unwrap_err()
                .contains(source)
        );
    }

    #[test]
    fn source_census_skips_target_and_git_directories() {
        let repo = fixture();
        let registry = registry(&[RULE, PRODUCER]);
        let baseline = snapshot_review(repo.path(), &registry).unwrap();
        fs::write(repo.path().join("Cargo.toml"), "[workspace]").unwrap();
        for directory in ["target", "tests/ci/.git"] {
            let directory = repo.path().join(directory);
            fs::create_dir_all(&directory).unwrap();
            fs::write(directory.join("generated.rs"), "irrelevant").unwrap();
            fs::write(
                directory.join("CACHEDIR.TAG"),
                "Signature: 8a477f597d28d172789f06886806bc55",
            )
            .unwrap();
        }
        assert_eq!(baseline, snapshot_review(repo.path(), &registry).unwrap());
    }

    #[test]
    fn force_tracked_rust_under_generated_target_is_included() {
        let repo = fixture();
        let registry = registry(&[RULE, PRODUCER]);
        let baseline = snapshot_review(repo.path(), &registry).unwrap();
        fs::write(repo.path().join("Cargo.toml"), "[workspace]").unwrap();
        fs::create_dir_all(repo.path().join("target")).unwrap();
        fs::write(
            repo.path().join("target/CACHEDIR.TAG"),
            "Signature: 8a477f597d28d172789f06886806bc55",
        )
        .unwrap();
        let source = "target/forced.rs";
        fs::write(repo.path().join(source), "fn custom() {}").unwrap();
        let git = |args: &[&str]| {
            let mut command = std::process::Command::new("git");
            command.current_dir(repo.path()).args(args);
            for (name, _) in std::env::vars_os() {
                if name.to_str().is_some_and(|name| name.starts_with("GIT_")) {
                    command.env_remove(name);
                }
            }
            assert!(command.status().unwrap().success());
        };
        git(&["init", "--quiet"]);
        git(&["add", "-f", "--", source]);
        let changed = snapshot_review(repo.path(), &registry).unwrap();
        assert!(
            compare_review(&baseline, &changed)
                .unwrap_err()
                .contains(source)
        );
    }

    #[test]
    fn prior_partial_scope_cannot_be_used_for_complete_strict_review() {
        let repo = fixture();
        let registry = registry(&[RULE, PRODUCER]);
        let snapshot = snapshot_review(repo.path(), &registry).unwrap();
        let mut old = serde_json::to_value(&snapshot).unwrap();
        old.as_object_mut().unwrap().remove("source_census_scope");
        let bytes = serde_json::to_vec(&old).unwrap();
        let digest = format!("sha256:{:x}", Sha256::digest(&bytes));
        let old = decode_review(&bytes, &digest).unwrap();
        assert!(
            compare_review(&old, &snapshot)
                .unwrap_err()
                .contains("complete repository Rust source inventory")
        );
    }

    #[cfg(unix)]
    #[test]
    fn source_census_refuses_symlink_file_and_symlink_directory() {
        let repo = fixture();
        let registry = registry(&[RULE, PRODUCER]);
        let outside = tempfile::tempdir().unwrap();
        fs::write(
            outside.path().join("other.rs"),
            "fn policy() -> bool { true }",
        )
        .unwrap();
        let linked_file = repo.path().join("crates/fixture/src/linked.rs");
        std::os::unix::fs::symlink(outside.path().join("other.rs"), &linked_file).unwrap();
        assert!(
            snapshot_review(repo.path(), &registry)
                .unwrap_err()
                .contains("nonregular")
        );
        fs::remove_file(linked_file).unwrap();
        std::os::unix::fs::symlink(
            outside.path(),
            repo.path().join("crates/fixture/src/linked_directory"),
        )
        .unwrap();
        assert!(
            snapshot_review(repo.path(), &registry)
                .unwrap_err()
                .contains("nonregular")
        );
    }

    #[test]
    fn historical_binding_without_production_inventory_cannot_be_strict_baseline() {
        let repo = fixture();
        let registry = registry(&[RULE, PRODUCER]);
        let snapshot = snapshot_review(repo.path(), &registry).unwrap();
        let mut historical = serde_json::to_value(&snapshot).unwrap();
        historical
            .as_object_mut()
            .unwrap()
            .remove("production_source_digests");
        historical
            .as_object_mut()
            .unwrap()
            .remove("proof_input_shapes");
        historical
            .as_object_mut()
            .unwrap()
            .remove("source_census_scope");
        let bytes = serde_json::to_vec(&historical).unwrap();
        let digest = format!("sha256:{:x}", Sha256::digest(&bytes));
        let historical = decode_review(&bytes, &digest).unwrap();
        assert_eq!(
            object_bindings(&historical).unwrap(),
            object_bindings(&snapshot).unwrap()
        );
        assert!(compare_review(&historical, &snapshot).is_err());
    }

    #[test]
    fn review_binding_requires_every_exact_negative_schedule() {
        let repo = fixture();
        fs::write(repo.path().join(ROOT), PROOF.replace("} }", "} #[cfg(cockpit_verus_negative_second)] fn reject_second() { assert(accepted(8)); } }")).unwrap();
        let mut registered: serde_json::Value =
            serde_json::from_slice(&registry(&[RULE, PRODUCER])).unwrap();
        registered[0]["phases"] = serde_json::json!([
            {"name":"positive","cfg":null,"positive":"rule::accepted","negative":"rule::reject_wrong","assertion":"assert(accepted(9))"},
            {"name":"negative","cfg":"cockpit_verus_negative","positive":"rule::accepted","negative":"rule::reject_wrong","assertion":"assert(accepted(9))"},
            {"name":"negativeSecond","cfg":"cockpit_verus_negative_second","positive":"rule::accepted","negative":"rule::reject_second","assertion":"assert(accepted(8))"}
        ]);
        let encode = |value: &serde_json::Value| serde_json::to_vec(value).unwrap();
        let accepted = snapshot_review(repo.path(), &encode(&registered)).unwrap();
        registered[0]["phases"][2]["assertion"] = serde_json::json!("assert(accepted(7))");
        assert!(snapshot_review(repo.path(), &encode(&registered)).is_err());
        registered[0]["phases"].as_array_mut().unwrap().pop();
        assert!(snapshot_review(repo.path(), &encode(&registered)).is_err());
        assert_eq!(object_bindings(&accepted).unwrap().len(), 3);
    }

    #[test]
    fn producer_change_without_proof_change_cannot_preserve_the_review_binding() {
        let repo = fixture();
        let registry = registry(&[RULE, PRODUCER]);
        let accepted = snapshot_review(repo.path(), &registry).unwrap();
        fs::write(repo.path().join(PRODUCER), "fn evaluate() -> bool { true }").unwrap();
        let candidate = snapshot_review(repo.path(), &registry).unwrap();
        assert!(
            compare_review(&accepted, &candidate)
                .unwrap_err()
                .contains(PRODUCER)
        );
    }

    #[test]
    fn registry_cannot_omit_a_root_shared_rule_or_approved_producer() {
        let repo = fixture();
        assert!(snapshot_review(repo.path(), b"[]").is_err());
        assert!(snapshot_review(repo.path(), &registry(&[PRODUCER])).is_err());
        let original = snapshot_review(repo.path(), &registry(&[RULE, PRODUCER])).unwrap();
        let changed = snapshot_review(repo.path(), &registry(&[RULE])).unwrap();
        assert!(compare_review(&original, &changed).is_err());
    }
}
