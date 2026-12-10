use super::*;

pub(crate) struct DuplicateKeySeed;

pub(crate) struct DuplicateKeyVisitor;

impl<'de> DeserializeSeed<'de> for DuplicateKeySeed {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(DuplicateKeyVisitor)
    }
}

impl<'de> Visitor<'de> for DuplicateKeyVisitor {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value without duplicate object keys")
    }

    fn visit_bool<E>(self, _value: bool) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_i64<E>(self, _value: i64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_u64<E>(self, _value: u64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_f64<E>(self, _value: f64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_str<E>(self, _value: &str) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_none<E>(self) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(DuplicateKeyVisitor)
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        while sequence.next_element_seed(DuplicateKeySeed)?.is_some() {}
        Ok(())
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut keys = std::collections::BTreeSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !keys.insert(key.clone()) {
                return Err(serde::de::Error::custom(format!(
                    "duplicate JSON object key: {key}"
                )));
            }
            map.next_value_seed(DuplicateKeySeed)?;
        }
        Ok(())
    }
}

pub(crate) fn reject_duplicate_json_keys(bytes: &[u8]) -> Result<(), String> {
    let mut deserializer = serde_json::Deserializer::from_slice(bytes);
    deserializer
        .deserialize_any(DuplicateKeyVisitor)
        .map_err(|error| error.to_string())?;
    deserializer.end().map_err(|error| error.to_string())
}

pub(crate) fn read_contract(path: &Path) -> Result<cockpit_protocol::Contract, ObserverError> {
    Ok(read_contract_document(path)?.contract)
}

pub(crate) fn read_contract_document(
    path: &Path,
) -> Result<CanonicalContractDocument, ObserverError> {
    let bytes = read_governance_bytes(path).map_err(|source| ObserverError::Read {
        path: path.into(),
        source,
    })?;
    parse_contract_document(&bytes, path)
}

pub(crate) struct CanonicalContractDocument {
    pub contract: cockpit_protocol::Contract,
    pub digest: Digest,
    pub file_digest: Digest,
}

pub(crate) fn canonical_contract_digest(
    value: &serde_json::Value,
) -> Result<Digest, serde_json::Error> {
    cockpit_protocol::digest_json(value)
}

pub(crate) fn parse_contract_document(
    bytes: &[u8],
    path: &Path,
) -> Result<CanonicalContractDocument, ObserverError> {
    reject_duplicate_json_keys(bytes).map_err(|message| ObserverError::State {
        path: path.to_path_buf(),
        message: format!("invalid Contract JSON: {message}"),
    })?;
    let raw: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|error| ObserverError::State {
            path: path.to_path_buf(),
            message: error.to_string(),
        })?;
    let contract: cockpit_protocol::Contract =
        serde_json::from_value(raw.clone()).map_err(|error| ObserverError::State {
            path: path.to_path_buf(),
            message: format!("invalid work item contract: {error}"),
        })?;
    contract.validate().map_err(|errors| ObserverError::State {
        path: path.to_path_buf(),
        message: format!(
            "invalid work item contract invariants: {}",
            errors.join("; ")
        ),
    })?;
    let digest = canonical_contract_digest(&raw).map_err(|error| ObserverError::State {
        path: path.to_path_buf(),
        message: error.to_string(),
    })?;
    let file_digest = Digest::sha256_bytes(bytes);
    Ok(CanonicalContractDocument {
        contract,
        digest,
        file_digest,
    })
}

pub(crate) fn parse_contract_bytes(
    bytes: &[u8],
    path: &Path,
) -> Result<cockpit_protocol::Contract, ObserverError> {
    Ok(parse_contract_document(bytes, path)?.contract)
}

pub(crate) fn require_green_governance(
    root: &Path,
    contract_path: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    operation: &str,
) -> Result<(), ObserverError> {
    require_green_governance_internal(root, contract_path, contract, snapshot, operation, None)
}

pub(crate) fn require_green_governance_with_runtime(
    root: &Path,
    contract_path: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    operation: &str,
    runtime: &RuntimeContext,
) -> Result<(), ObserverError> {
    require_green_governance_internal(
        root,
        contract_path,
        contract,
        snapshot,
        operation,
        Some(runtime),
    )
}

pub(crate) fn require_green_governance_internal(
    root: &Path,
    contract_path: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    operation: &str,
    current_runtime: Option<&RuntimeContext>,
) -> Result<(), ObserverError> {
    if matches!(operation, "finish" | "archive") {
        let decision = governance_decision_for_pre_execution_boundary(
            root,
            contract,
            snapshot,
            current_runtime,
            None,
        )?;
        let decision = apply_current_preflight_review_evidence(
            root,
            contract,
            decision,
            false,
            current_runtime,
        )?;
        if decision.state != DecisionState::Green {
            return Err(ObserverError::State {
                path: contract_path.to_path_buf(),
                message: format!(
                    "{operation} requires a green governance decision (state={:?}, blockers={:?}, unknowns={:?})",
                    decision.state, decision.blockers, decision.unknowns
                ),
            });
        }
        return Ok(());
    }
    require_green_governance_internal_with_archive(
        root,
        contract_path,
        contract,
        snapshot,
        operation,
        current_runtime,
        false,
    )
}

pub(crate) fn require_green_governance_for_archived_contract(
    root: &Path,
    contract_path: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    operation: &str,
    current_runtime: Option<&RuntimeContext>,
) -> Result<(), ObserverError> {
    require_green_governance_internal_with_archive(
        root,
        contract_path,
        contract,
        snapshot,
        operation,
        current_runtime,
        true,
    )
}

pub(crate) fn require_green_governance_internal_with_archive(
    root: &Path,
    contract_path: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    operation: &str,
    current_runtime: Option<&RuntimeContext>,
    archived: bool,
) -> Result<(), ObserverError> {
    let decision = if archived {
        governance_decision_for_archived_contract_internal(
            root,
            contract,
            snapshot,
            current_runtime,
        )?
    } else {
        governance_decision_for_contract_internal(root, contract, snapshot, current_runtime)?
    };
    if decision.state != DecisionState::Green {
        return Err(ObserverError::State {
            path: contract_path.to_path_buf(),
            message: format!(
                "{operation} requires a green governance decision (state={:?}, blockers={:?}, unknowns={:?})",
                decision.state, decision.blockers, decision.unknowns
            ),
        });
    }
    Ok(())
}
