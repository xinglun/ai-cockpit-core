use super::*;

#[path = "historical_archive/historical_archive_rule.rs"]
mod historical_archive_rule;
use historical_archive_rule::historical_archive_authorized;

pub(crate) struct HistoricalArchiveAuthorityFacts<'a> {
    pub(crate) repository_id: &'a str,
    pub(crate) work_item_id: &'a str,
    pub(crate) contract: &'a Contract,
    pub(crate) contract_value: &'a Value,
    pub(crate) owner: &'a Value,
    pub(crate) occurred_at: DateTime<Utc>,
    pub(crate) termination: Option<Value>,
}

pub(crate) fn validate_historical_archive_authority(
    root: &Path,
    facts: HistoricalArchiveAuthorityFacts<'_>,
    declared: &ArchivePublicationAuthority,
) -> Result<(), ObserverError> {
    let HistoricalArchiveAuthorityFacts {
        repository_id,
        work_item_id: wi,
        contract,
        contract_value,
        owner,
        occurred_at,
        termination,
    } = facts;
    let invalid = || error(root, "historical_archive_authority_binding_invalid");
    if contract.repository_id != repository_id || contract.work_item_id != wi {
        return Err(invalid());
    }
    let policy = contract
        .task_authorization_policy()
        .map_err(|e| error(root, e))?
        .ok_or_else(invalid)?;
    let (owner, owner_receipt_digest) =
        validate_owner_decision(root, wi, contract, contract_value, owner)?;
    let owner_at = DateTime::parse_from_rfc3339(&owner.recorded_at).map_err(|_| invalid())?;
    let task = owner_bound_task_projection(root, wi, contract, &policy, contract_value, &owner)?;
    let expected = ArchivePublicationAuthority {
        grant_id: task.grant_id.clone().ok_or_else(invalid)?,
        scope_digest: task.scope_digest.clone().ok_or_else(invalid)?,
        owner_receipt_digest,
    };
    let deadline = policy
        .expires_at
        .as_deref()
        .map(DateTime::parse_from_rfc3339)
        .transpose()
        .map_err(|_| invalid())?;
    let no_termination = termination
        .map(|value| validate_bound_termination(root, repository_id, wi, &task, &policy, value))
        .transpose()?
        .is_none();
    if !historical_archive_authorized!(
        &expected,
        declared,
        policy
            .allowed_actions
            .iter()
            .any(|action| action == "archive_when_reviewed"),
        owner_at,
        occurred_at,
        deadline,
        no_termination
    ) {
        return Err(invalid());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn historical_archive_authority_binds_scope_review_action_and_cutoff() {
        let path = Path::new("committed-authority-fixture");
        let repository_id = Digest::sha256_bytes(b"fixture repository");
        let id = "WI-040-archive-authority";
        let fixture = |actions: Value, expires: &str| {
            json!({
                "protocolVersion": 1, "repositoryId": repository_id, "workItemId": id,
                "intent": "deterministic archive authority fixture", "goal": "close the fixture",
                "scope":["src/lib.rs"], "outOfScope":[], "risk":"normal", "authority":"authorized",
                "acceptanceCriteria":["bound"], "requiredEvidenceClasses":[],
                "baseRevision":"0000000000000000000000000000000000000000",
                "projectProfileDigest":Digest::sha256_bytes(b"profile"),
                "repositorySnapshotDigest":Digest::sha256_bytes(b"snapshot"),
                "governanceProfile":{"taskAuthorization":{
                    "schemaVersion":1, "agentActor":"agent:fixture",
                    "authoritySource":"conversation:fixture", "allowedActions":actions,
                    "closeoutActions":[], "expiresAt":expires
                }}
            })
        };
        let owner_for = |raw: &Value, owner_at: &str| {
            json!({
                "schemaVersion":1,"repositoryId":repository_id,"workItemId":id,
                "contractDigest":cockpit_protocol::digest_json(raw).unwrap(),
                "preflightDecisionDigest":Digest::sha256_bytes(b"preflight"),
                "repositorySnapshotDigest":Digest::sha256_bytes(b"snapshot"),
                "decisionId":"contract-preflight-review","decision":"confirm_review",
                "recordedBy":"fixture:owner","reason":"fixture fixed owner review","recordedAt":owner_at
            })
        };
        let raw = fixture(json!(["archive_when_reviewed"]), "2026-12-15T01:00:00Z");
        let owner = owner_for(&raw, "2026-12-10T01:00:00Z");
        let contract: Contract = serde_json::from_value(raw.clone()).unwrap();
        let policy = contract.task_authorization_policy().unwrap().unwrap();
        let (typed_owner, owner_receipt_digest) =
            validate_owner_decision(path, id, &contract, &raw, &owner).unwrap();
        let projection =
            owner_bound_task_projection(path, id, &contract, &policy, &raw, &typed_owner).unwrap();
        let expected = ArchivePublicationAuthority {
            grant_id: projection.grant_id.unwrap(),
            scope_digest: projection.scope_digest.unwrap(),
            owner_receipt_digest,
        };
        let verify = |raw: &Value,
                      owner: &Value,
                      expected: &ArchivePublicationAuthority,
                      repository_id: &str,
                      id: &str,
                      time: &str,
                      ending: Option<Value>| {
            let contract: Contract = serde_json::from_value(raw.clone()).unwrap();
            validate_historical_archive_authority(
                path,
                HistoricalArchiveAuthorityFacts {
                    repository_id,
                    work_item_id: id,
                    contract: &contract,
                    contract_value: raw,
                    owner,
                    occurred_at: DateTime::parse_from_rfc3339(time).unwrap().to_utc(),
                    termination: ending,
                },
                expected,
            )
        };
        let at = "2026-12-11T01:00:00Z";
        let repo = repository_id.as_str();
        assert!(verify(&raw, &owner, &expected, repo, id, at, None).is_ok());
        assert!(
            verify(
                &raw,
                &owner,
                &expected,
                repo,
                id,
                "2026-12-15T00:59:59Z",
                None
            )
            .is_ok()
        );
        assert!(
            verify(
                &raw,
                &owner,
                &expected,
                repo,
                id,
                "2026-12-15T01:00:01Z",
                None
            )
            .is_err()
        );
        assert!(
            verify(
                &raw,
                &owner,
                &expected,
                repo,
                id,
                "2026-12-15T01:00:00Z",
                None
            )
            .is_err()
        );
        assert!(
            verify(
                &raw,
                &owner,
                &expected,
                repo,
                id,
                "2026-12-09T01:00:00Z",
                None
            )
            .is_err()
        );
        assert!(verify(&raw, &owner, &expected, "foreign", id, at, None).is_err());
        assert!(verify(&raw, &owner, &expected, repo, "WI-041-unrelated", at, None).is_err());
        let mut changed_owner = owner.clone();
        changed_owner["recordedBy"] = "fixture:different-owner".into();
        assert!(verify(&raw, &changed_owner, &expected, repo, id, at, None).is_err());
        let mut changed_contract = raw.clone();
        changed_contract["scope"] = json!(["src/**"]);
        let changed_owner = owner_for(&changed_contract, "2026-12-10T01:00:00Z");
        assert!(
            verify(
                &changed_contract,
                &changed_owner,
                &expected,
                repo,
                id,
                at,
                None
            )
            .is_err()
        );
        for changed in [
            ArchivePublicationAuthority {
                grant_id: Digest::sha256_bytes(b"foreign grant"),
                scope_digest: expected.scope_digest.clone(),
                owner_receipt_digest: expected.owner_receipt_digest.clone(),
            },
            ArchivePublicationAuthority {
                grant_id: expected.grant_id.clone(),
                scope_digest: Digest::sha256_bytes(b"foreign scope"),
                owner_receipt_digest: expected.owner_receipt_digest.clone(),
            },
        ] {
            assert!(verify(&raw, &owner, &changed, repo, id, at, None).is_err());
        }
        let mut termination = json!({
            "schemaVersion":1,"repositoryId":repository_id,"workItemId":id,
            "grantId":expected.grant_id,"scopeDigest":expected.scope_digest,
            "request":{
                "schemaVersion":1, "grantId":expected.grant_id,"decision":"withdrawn",
                "caller":{"schemaVersion":1,"actor":"agent:fixture","authoritySource":"conversation:fixture","assurance":"self_declared"},
                "reason":"fixture ending"
            },
            "recordedAt":"2026-12-10T02:00:00Z", "runtimeVersion":"fixture",
            "runtimeDigest":Digest::sha256_bytes(b"runtime")
        });
        termination["recordDigest"] =
            serde_json::json!(cockpit_protocol::digest_json(&termination).unwrap());
        let bound_task =
            owner_bound_task_projection(path, id, &contract, &policy, &raw, &typed_owner).unwrap();
        assert!(
            validate_bound_termination(path, repo, id, &bound_task, &policy, termination.clone())
                .is_ok()
        );
        let denied = verify(&raw, &owner, &expected, repo, id, at, Some(termination)).unwrap_err();
        assert!(
            denied
                .to_string()
                .contains("historical_archive_authority_binding_invalid")
        );
        let not_archive = fixture(json!(["run_verification"]), "2026-12-15T01:00:00Z");
        let not_archive_owner = owner_for(&not_archive, "2026-12-10T01:00:00Z");
        let not_archive_contract: Contract = serde_json::from_value(not_archive.clone()).unwrap();
        let not_archive_policy = not_archive_contract
            .task_authorization_policy()
            .unwrap()
            .unwrap();
        let (not_archive_typed, owner_receipt_digest) = validate_owner_decision(
            path,
            id,
            &not_archive_contract,
            &not_archive,
            &not_archive_owner,
        )
        .unwrap();
        let no_archive = owner_bound_task_projection(
            path,
            id,
            &not_archive_contract,
            &not_archive_policy,
            &not_archive,
            &not_archive_typed,
        )
        .unwrap();
        let no_archive_token = ArchivePublicationAuthority {
            grant_id: no_archive.grant_id.unwrap(),
            scope_digest: no_archive.scope_digest.unwrap(),
            owner_receipt_digest,
        };
        assert!(
            verify(
                &not_archive,
                &not_archive_owner,
                &no_archive_token,
                repo,
                id,
                at,
                None
            )
            .is_err()
        );
    }
}
