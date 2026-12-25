use serde_json::{Value, json};

use super::archive::{self, EvidenceArchiveError as ArchiveError};
use cockpit_core::Digest as ArchiveDigest;
use cockpit_protocol::ci_admission::{NativeExecutionEnvelope, UntrustedEvidenceArchiveManifest};
use cockpit_verification::VerificationReceipt as ArchiveNativeReceipt;

fn archive2a_native() -> Vec<u8> {
    let work_item_id = "WI-SYNTHETIC-NATIVE";
    let repository_id = ArchiveDigest::sha256_bytes(b"synthetic archive repository").to_string();
    let runtime_version = "0.0.1";
    let runtime_digest = ArchiveDigest::sha256_bytes(b"synthetic runtime").to_string();
    let contract_digest = ArchiveDigest::sha256_bytes(b"synthetic contract").to_string();
    let snapshot_digest = ArchiveDigest::sha256_bytes(b"synthetic source snapshot").to_string();
    let command_digest = ArchiveDigest::sha256_bytes(b"synthetic command").to_string();
    let output_digest = ArchiveDigest::sha256_bytes(
        br#"{"success":true,"exitCode":0,"terminationSignal":null,"stdout":[],"stderr":[],"stdoutTruncated":false,"stderrTruncated":false,"timedOut":false}"#,
    )
    .to_string();
    let result = json!({
        "nodeId": "synthetic-command-0",
        "passed": true,
        "reused": false,
        "protected": false,
        "action": "execute",
        "state": "not_applicable",
        "reason": "reuse_not_configured",
        "receiptId": null,
        "outputDigest": output_digest,
        "outputTruncated": false,
        "timedOut": false,
        "satisfiedBy": "execution"
    });
    let record = json!({
        "nodeId": "synthetic-command-0",
        "commandDigest": command_digest,
        "timeoutSeconds": 60,
        "deadlineMs": 60001,
        "spawned": true,
        "passed": true,
        "exitCode": 0,
        "terminationSignal": null,
        "stdout": "",
        "stderr": "",
        "stdoutTruncated": false,
        "stderrTruncated": false,
        "timedOut": false,
        "elapsedMs": 1
    });
    let plan_receipt = json!({
        "schemaVersion": 1,
        "workItemId": work_item_id,
        "repositoryId": repository_id,
        "repositorySnapshotDigest": snapshot_digest,
        "baseRevision": "1111111111111111111111111111111111111111",
        "timeoutSeconds": 60,
        "stage": "task",
        "initialTier": "T0",
        "finalTier": "T0",
        "assurance": "self_declared",
        "requiredTier": "T0",
        "requiredAssurance": "self_declared",
        "policyRefs": ["synthetic-fixture-policy"],
        "affectedPaths": ["src/synthetic.rs"],
        "selectionReasons": ["synthetic parser fixture"],
        "executedNodes": ["synthetic-command-0"],
        "reusedNodes": [],
        "sharedNodes": [],
        "escalations": [],
        "planningElapsedMs": 0,
        "executionElapsedMs": 1,
        "savedExecutions": 0
    });
    let cost_observation = json!({
        "schemaVersion": 1,
        "confidence": "complete",
        "repositoryId": repository_id,
        "runtimeVersion": runtime_version,
        "runtimeDigest": runtime_digest,
        "nodesPlanned": 1,
        "nodesExecuted": 1,
        "nodesReused": 0,
        "protectedNodesExecuted": 0,
        "processesSpawned": 1,
        "maxConcurrentProcesses": 1,
        "planningElapsedMs": 0,
        "executionElapsedMs": 1,
        "elapsedMs": 1,
        "passed": true,
        "advisoryOnly": true,
        "unknowns": []
    });
    let receipt = json!({
        "workItemId": work_item_id,
        "repositoryId": repository_id,
        "runtimeVersion": runtime_version,
        "runtimeDigest": runtime_digest,
        "timeoutSeconds": 60,
        "results": [result],
        "executionRecords": [record],
        "receiptCandidates": [],
        "nodesPlanned": 1,
        "nodesExecuted": 1,
        "nodesReused": 0,
        "rerunStale": 0,
        "rerunUnknown": 0,
        "protectedNodesExecuted": 0,
        "protectedNodesSkipped": 0,
        "planningElapsedMs": 0,
        "executionElapsedMs": 1,
        "processesSpawned": 1,
        "maxConcurrentProcesses": 1,
        "processSpawnFailures": 0,
        "gitCalls": 0,
        "filesRead": 0,
        "filesHashed": 0,
        "elapsedMs": 1,
        "passed": true,
        "planReceipt": plan_receipt,
        "costObservation": cost_observation
    });
    let receipt_digest = cockpit_protocol::digest_json(&receipt).unwrap();
    let envelope = json!({
        "protocolVersion": 1,
        "evidenceSchemaVersion": 2,
        "workItemId": work_item_id,
        "repositoryId": repository_id,
        "runtimeVersion": runtime_version,
        "runtimeDigest": runtime_digest,
        "contractDigest": contract_digest,
        "repositorySnapshotDigest": snapshot_digest,
        "passed": true,
        "receiptDigest": receipt_digest,
        "captureMode": "full_capture",
        "createdAt": "2025-01-01T00:00:00Z",
        "receipt": receipt
    });
    serde_json::to_vec(&envelope).unwrap()
}
fn archive2a_crc(raw: &[u8]) -> u32 {
    let mut crc = !0_u32;
    for byte in raw {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb88320_u32 & 0_u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

fn archive2a_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}
fn archive2a_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn archive2a_zip(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut directory = Vec::new();
    for (name, raw) in entries {
        let offset = out.len() as u32;
        let crc = archive2a_crc(raw);
        archive2a_u32(&mut out, 0x04034b50);
        for value in [20, 0, 0, 0, 0] {
            archive2a_u16(&mut out, value);
        }
        for value in [crc, raw.len() as u32, raw.len() as u32] {
            archive2a_u32(&mut out, value);
        }
        archive2a_u16(&mut out, name.len() as u16);
        archive2a_u16(&mut out, 0);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(raw);
        archive2a_u32(&mut directory, 0x02014b50);
        for value in [0x0314, 20, 0, 0, 0, 0] {
            archive2a_u16(&mut directory, value);
        }
        for value in [crc, raw.len() as u32, raw.len() as u32] {
            archive2a_u32(&mut directory, value);
        }
        for value in [name.len() as u16, 0, 0, 0, 0] {
            archive2a_u16(&mut directory, value);
        }
        archive2a_u32(&mut directory, 0o100600 << 16);
        archive2a_u32(&mut directory, offset);
        directory.extend_from_slice(name.as_bytes());
    }
    let directory_start = out.len() as u32;
    out.extend_from_slice(&directory);
    archive2a_u32(&mut out, 0x06054b50);
    for value in [0, 0, entries.len() as u16, entries.len() as u16] {
        archive2a_u16(&mut out, value);
    }
    archive2a_u32(&mut out, directory.len() as u32);
    archive2a_u32(&mut out, directory_start);
    archive2a_u16(&mut out, 0);
    out
}

fn archive2a_bundle(native: Vec<u8>) -> Vec<u8> {
    let manifest = json!({"schemaVersion":1,"entries":[{
        "path":"receipts/verification.json","role":"native_verification_evidence",
        "bytes":native.len(),"digest":ArchiveDigest::sha256_bytes(&native)
    }]});
    archive2a_zip(&[
        ("manifest.json", serde_json::to_vec(&manifest).unwrap()),
        ("receipts/verification.json", native),
    ])
}

fn archive2a_reject(raw: &[u8], expected: ArchiveError) {
    let actual =
        archive::inspect_untrusted_evidence_archive(raw, &ArchiveDigest::sha256_bytes(raw));
    assert_eq!(actual.unwrap_err(), expected);
}

fn archive2a_central(raw: &[u8]) -> usize {
    let eocd = raw.len() - 22;
    u32::from_le_bytes(raw[eocd + 16..eocd + 20].try_into().unwrap()) as usize
}

fn archive2a_deflate(raw: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(raw).unwrap();
    encoder.finish().unwrap()
}

fn archive2a_zip_encoded(
    entries: &[(&str, Vec<u8>)],
    deflate: bool,
    descriptor: Option<bool>,
) -> Vec<u8> {
    let mut out = Vec::new();
    let mut directory = Vec::new();
    for (name, raw) in entries {
        let offset = out.len() as u32;
        let crc = archive2a_crc(raw);
        let data = if deflate {
            archive2a_deflate(raw)
        } else {
            raw.clone()
        };
        let flags = if descriptor.is_some() { 8 } else { 0 };
        let method = if deflate { 8 } else { 0 };
        archive2a_u32(&mut out, 0x04034b50);
        for v in [20, flags, method, 0, 0] {
            archive2a_u16(&mut out, v);
        }
        for v in if descriptor.is_some() {
            [0, 0, 0]
        } else {
            [crc, data.len() as u32, raw.len() as u32]
        } {
            archive2a_u32(&mut out, v);
        }
        archive2a_u16(&mut out, name.len() as u16);
        archive2a_u16(&mut out, 0);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&data);
        if let Some(signed) = descriptor {
            if signed {
                archive2a_u32(&mut out, 0x08074b50);
            }
            for v in [crc, data.len() as u32, raw.len() as u32] {
                archive2a_u32(&mut out, v);
            }
        }
        archive2a_u32(&mut directory, 0x02014b50);
        for v in [0x0314, 20, flags, method, 0, 0] {
            archive2a_u16(&mut directory, v);
        }
        for v in [crc, data.len() as u32, raw.len() as u32] {
            archive2a_u32(&mut directory, v);
        }
        for v in [name.len() as u16, 0, 0, 0, 0] {
            archive2a_u16(&mut directory, v);
        }
        archive2a_u32(&mut directory, 0o100600 << 16);
        archive2a_u32(&mut directory, offset);
        directory.extend_from_slice(name.as_bytes());
    }
    let start = out.len() as u32;
    out.extend_from_slice(&directory);
    archive2a_u32(&mut out, 0x06054b50);
    for v in [0, 0, entries.len() as u16, entries.len() as u16] {
        archive2a_u16(&mut out, v);
    }
    archive2a_u32(&mut out, directory.len() as u32);
    archive2a_u32(&mut out, start);
    archive2a_u16(&mut out, 0);
    out
}

fn archive2a_inventory(natives: &[(&str, Vec<u8>)]) -> Vec<(String, Vec<u8>)> {
    let entries = natives
        .iter()
        .map(|(path, bytes)| {
            json!({
                "path":path,"role":"native_verification_evidence","bytes":bytes.len(),
                "digest":ArchiveDigest::sha256_bytes(bytes)
            })
        })
        .collect::<Vec<_>>();
    let mut values = vec![(
        "manifest.json".to_owned(),
        serde_json::to_vec(&json!({"schemaVersion":1,"entries":entries})).unwrap(),
    )];
    values.extend(
        natives
            .iter()
            .map(|(path, raw)| ((*path).to_owned(), raw.clone())),
    );
    values
}

fn archive2a_bundle_encoded(
    natives: &[(&str, Vec<u8>)],
    deflate: bool,
    descriptor: Option<bool>,
) -> Vec<u8> {
    let entries = archive2a_inventory(natives);
    let borrowed = entries
        .iter()
        .map(|(path, bytes)| (path.as_str(), bytes.clone()))
        .collect::<Vec<_>>();
    archive2a_zip_encoded(&borrowed, deflate, descriptor)
}

fn archive2a_insert_first(raw: &[u8], at: usize, bytes: &[u8]) -> Vec<u8> {
    let old_central = archive2a_central(raw);
    let mut changed = raw.to_vec();
    changed.splice(at..at, bytes.iter().copied());
    let central = old_central + bytes.len();
    let eocd = changed.len() - 22;
    changed[eocd + 16..eocd + 20].copy_from_slice(&(central as u32).to_le_bytes());
    let count = u16::from_le_bytes(changed[eocd + 10..eocd + 12].try_into().unwrap());
    let mut entry = central;
    for _ in 0..count {
        let offset = u32::from_le_bytes(changed[entry + 42..entry + 46].try_into().unwrap());
        if offset as usize >= at {
            changed[entry + 42..entry + 46]
                .copy_from_slice(&(offset + bytes.len() as u32).to_le_bytes());
        }
        let name = u16::from_le_bytes(changed[entry + 28..entry + 30].try_into().unwrap()) as usize;
        let extra =
            u16::from_le_bytes(changed[entry + 30..entry + 32].try_into().unwrap()) as usize;
        let comment =
            u16::from_le_bytes(changed[entry + 32..entry + 34].try_into().unwrap()) as usize;
        entry += 46 + name + extra + comment;
    }
    changed
}

fn archive2a_claims_native(count: usize, prefix: &str) -> Vec<u8> {
    let mut envelope: Value = serde_json::from_slice(&archive2a_native()).unwrap();
    let mut result = envelope["receipt"]["results"][0].clone();
    let mut record = envelope["receipt"]["executionRecords"][0].clone();
    record["stdout"] = json!("");
    record["stderr"] = json!("");
    record["elapsedMs"] = json!(0);
    result["outputDigest"] = json!(ArchiveDigest::sha256_bytes(br#"{"success":true,"exitCode":0,"terminationSignal":null,"stdout":[],"stderr":[],"stdoutTruncated":false,"stderrTruncated":false,"timedOut":false}"#));
    let mut results = Vec::new();
    let mut records = Vec::new();
    let mut nodes = Vec::new();
    for index in 0..count {
        let node = format!("{prefix}-{index}");
        let mut next_result = result.clone();
        next_result["nodeId"] = json!(node);
        let mut next_record = record.clone();
        next_record["nodeId"] = json!(node);
        results.push(next_result);
        records.push(next_record);
        nodes.push(node);
    }
    envelope["receipt"]["results"] = json!(results);
    envelope["receipt"]["executionRecords"] = json!(records);
    for name in ["nodesPlanned", "nodesExecuted", "processesSpawned"] {
        envelope["receipt"][name] = json!(count);
    }
    envelope["receipt"]["planReceipt"]["executedNodes"] = json!(nodes);
    envelope["receipt"]
        .as_object_mut()
        .unwrap()
        .remove("costObservation");
    envelope["receiptDigest"] = json!(cockpit_protocol::digest_json(&envelope["receipt"]).unwrap());
    serde_json::to_vec(&envelope).unwrap()
}

#[test]
fn ci_admission_archive_raw_limit_boundaries_need_no_large_allocation() {
    assert!(archive::check_raw_archive_size(64 * 1024 * 1024).is_ok());
    assert_eq!(
        archive::check_raw_archive_size(64 * 1024 * 1024 + 1),
        Err(ArchiveError::RawSize)
    );

    let one = 64_u64 * 1024 * 1024;
    let compressed = one.div_ceil(100);
    assert!(archive::check_declared_budgets(&[(compressed, one), (compressed, one)]).is_ok());
    assert_eq!(
        archive::check_declared_budgets(&[(compressed, one), (compressed, one), (1, 1)]),
        Err(ArchiveError::ExpandedSize)
    );
    assert!(archive::check_declared_budgets(&[(1, 100), (0, 0)]).is_ok());
    assert_eq!(
        archive::check_declared_budgets(&[(1, 101)]),
        Err(ArchiveError::ExpansionRatio)
    );
    assert_eq!(
        archive::check_declared_budgets(&[(0, 1)]),
        Err(ArchiveError::ExpansionRatio)
    );
    assert_eq!(
        archive::check_declared_budgets(&[(u64::MAX, 0), (1, 0)]),
        Err(ArchiveError::ExpansionRatio)
    );
}

#[test]
fn ci_admission_archive_wrong_digest_never_enters_decoder() {
    let entered = std::cell::Cell::new(false);
    let actual = archive::inspect_with_decoder(
        b"not a ZIP",
        &ArchiveDigest::sha256_bytes(b"different"),
        |_, _| {
            entered.set(true);
            Err(ArchiveError::NativeReceipt)
        },
    );
    assert_eq!(actual.unwrap_err(), ArchiveError::ArchiveDigest);
    assert!(!entered.get());
}

#[test]
fn ci_admission_archive_manifest_dto_is_strict_and_cannot_claim_authentication() {
    let valid = json!({"schemaVersion":1,"entries":[]});
    assert!(serde_json::from_value::<UntrustedEvidenceArchiveManifest>(valid.clone()).is_ok());
    for key in ["trusted", "providerAuthenticated", "command", "endpoint"] {
        let mut changed = valid.clone();
        changed[key] = true.into();
        assert!(serde_json::from_value::<UntrustedEvidenceArchiveManifest>(changed).is_err());
    }
    let duplicate = br#"{"schemaVersion":1,"schemaVersion":1,"entries":[]}"#;
    assert!(serde_json::from_slice::<UntrustedEvidenceArchiveManifest>(duplicate).is_err());
}

#[test]
fn ci_admission_archive_native_dto_preserves_current_wire_without_authentication() {
    let native = archive2a_native();
    let parsed: NativeExecutionEnvelope<ArchiveNativeReceipt> =
        serde_json::from_slice(&native).unwrap();
    assert_eq!(parsed.evidence_schema_version, 2);
    assert!(parsed.receipt.passed);
    let mut changed: Value = serde_json::from_slice(&native).unwrap();
    changed["providerAuthenticated"] = true.into();
    assert!(
        serde_json::from_value::<NativeExecutionEnvelope<ArchiveNativeReceipt>>(changed).is_err()
    );
}

#[test]
fn ci_admission_archive_valid_stored_native_is_only_untrusted_structure() {
    let raw = archive2a_bundle(archive2a_native());
    let observed =
        archive::inspect_untrusted_evidence_archive(&raw, &ArchiveDigest::sha256_bytes(&raw))
            .unwrap();
    assert_eq!(observed.receipts.len(), 1);
    assert_eq!(observed.members.len(), 2);
    for gap in [
        "independent_execution_source_unavailable",
        "producer_runtime_unverified",
        "current_consumer_command_binding_unavailable",
        "native_coverage_manifest_missing",
    ] {
        assert!(
            observed.gaps.iter().any(|value| value == gap),
            "missing gap: {gap}"
        );
    }
    assert_eq!(
        observed
            .members
            .iter()
            .find(|member| member.path == "receipts/verification.json")
            .unwrap()
            .raw,
        archive2a_native()
    );

    for signed in [false, true] {
        let streamed = archive2a_bundle_encoded(
            &[("receipts/verification.json", archive2a_native())],
            false,
            Some(signed),
        );
        let parsed = archive::inspect_untrusted_evidence_archive(
            &streamed,
            &ArchiveDigest::sha256_bytes(&streamed),
        )
        .unwrap();
        assert_eq!(parsed.receipts.len(), 1);
        assert!(
            parsed
                .gaps
                .iter()
                .any(|gap| gap == "producer_runtime_unverified")
        );
        let central = archive2a_central(&streamed);
        let compressed =
            u32::from_le_bytes(streamed[central + 20..central + 24].try_into().unwrap()) as usize;
        let data = 30 + "manifest.json".len();
        let descriptor_crc = data + compressed + if signed { 4 } else { 0 };
        let mut bad = streamed;
        bad[descriptor_crc] ^= 1;
        archive2a_reject(&bad, ArchiveError::ZipStructure);
    }
}

#[test]
fn ci_admission_archive_valid_deflate_has_the_same_untrusted_semantics() {
    let raw = archive2a_bundle_encoded(
        &[("receipts/verification.json", archive2a_native())],
        true,
        None,
    );
    let observed =
        archive::inspect_untrusted_evidence_archive(&raw, &ArchiveDigest::sha256_bytes(&raw))
            .unwrap();
    assert_eq!(observed.receipts.len(), 1);
    assert_eq!(
        observed
            .members
            .iter()
            .find(|member| member.path == "receipts/verification.json")
            .unwrap()
            .raw,
        archive2a_native()
    );

    for signed in [false, true] {
        let streamed = archive2a_bundle_encoded(
            &[("receipts/verification.json", archive2a_native())],
            true,
            Some(signed),
        );
        let parsed = archive::inspect_untrusted_evidence_archive(
            &streamed,
            &ArchiveDigest::sha256_bytes(&streamed),
        )
        .unwrap();
        assert_eq!(parsed.receipts.len(), 1);
        assert_eq!(
            parsed
                .members
                .iter()
                .find(|member| member.path == "receipts/verification.json")
                .unwrap()
                .raw,
            archive2a_native()
        );
    }
    let zipped = archive2a_bundle_encoded(
        &[("receipts/verification.json", archive2a_native())],
        true,
        None,
    );
    let central = archive2a_central(&zipped);
    let compressed = u32::from_le_bytes(zipped[central + 20..central + 24].try_into().unwrap());
    let data_end = 30 + "manifest.json".len() + compressed as usize;
    let mut trailing = archive2a_insert_first(&zipped, data_end, &[0]);
    let central = archive2a_central(&trailing);
    trailing[18..22].copy_from_slice(&(compressed + 1).to_le_bytes());
    trailing[central + 20..central + 24].copy_from_slice(&(compressed + 1).to_le_bytes());
    archive2a_reject(&trailing, ArchiveError::Checksum);
}

#[test]
fn ci_admission_archive_count_and_offsets_reject_before_decoder() {
    let valid = archive2a_bundle(archive2a_native());
    let eocd = valid.len() - 22;
    let mut count = valid.clone();
    count[eocd + 8..eocd + 12].copy_from_slice(&[65, 0, 65, 0]);
    let mut offset = valid.clone();
    offset[eocd + 16..eocd + 20].copy_from_slice(&(u32::MAX - 2).to_le_bytes());
    let mut length = valid.clone();
    length[eocd + 12..eocd + 16].copy_from_slice(&(u32::MAX - 1).to_le_bytes());
    for (raw, expected) in [
        (count, ArchiveError::DirectoryLimit),
        (offset, ArchiveError::DirectoryBounds),
        (length, ArchiveError::DirectoryBounds),
    ] {
        let entered = std::cell::Cell::new(false);
        let actual =
            archive::inspect_with_decoder(&raw, &ArchiveDigest::sha256_bytes(&raw), |_, _| {
                entered.set(true);
                Err(ArchiveError::NativeReceipt)
            });
        assert_eq!(actual.unwrap_err(), expected);
        assert!(!entered.get());
    }

    let names = (0..64)
        .map(|index| format!("entry-{index:03}.json"))
        .collect::<Vec<_>>();
    let entries = names
        .iter()
        .map(|name| (name.as_str(), b"{}".to_vec()))
        .collect::<Vec<_>>();
    let exact = archive2a_zip(&entries);
    let entered = std::cell::Cell::new(false);
    let result =
        archive::inspect_with_decoder(&exact, &ArchiveDigest::sha256_bytes(&exact), |_, _| {
            entered.set(true);
            Err(ArchiveError::NativeReceipt)
        });
    assert_eq!(result.unwrap_err(), ArchiveError::NativeReceipt);
    assert!(
        entered.get(),
        "exact64 directory bound must reach the injected decoder"
    );
}

#[test]
fn ci_admission_archive_zip64_multidisk_encryption_and_method_are_unsupported() {
    let valid = archive2a_bundle(archive2a_native());
    let eocd = valid.len() - 22;
    let central = archive2a_central(&valid);
    let mut zip64 = valid.clone();
    zip64[eocd + 8..eocd + 12].fill(0xff);
    let mut disk = valid.clone();
    disk[eocd + 4] = 1;
    let mut encrypted = valid.clone();
    encrypted[6] = 1;
    encrypted[central + 8] = 1;
    let mut method = valid.clone();
    method[8] = 12;
    method[central + 10] = 12;
    for raw in [zip64, disk, encrypted, method] {
        archive2a_reject(&raw, ArchiveError::UnsupportedFormat);
    }

    for id in [0x0001_u16, 0x7075, 0x6375, 0x9901] {
        let mut extra = Vec::new();
        archive2a_u16(&mut extra, id);
        archive2a_u16(&mut extra, 0);
        let mut changed = archive2a_insert_first(&valid, 30 + "manifest.json".len(), &extra);
        changed[28..30].copy_from_slice(&4_u16.to_le_bytes());
        archive2a_reject(&changed, ArchiveError::UnsupportedFormat);
    }
}

#[test]
fn ci_admission_archive_paths_aliases_duplicates_and_special_files_are_rejected() {
    for name in [
        "../receipt.json",
        "/receipt.json",
        "C:/receipt.json",
        "receipts\\receipt.json",
        "receipts//receipt.json",
        "receipts/./receipt.json",
        "receipts/../receipt.json",
        "receipt\0.json",
    ] {
        archive2a_reject(
            &archive2a_zip(&[(name, b"{}".to_vec())]),
            ArchiveError::Path,
        );
    }
    for name in ["manifest.json", "MANIFEST.JSON"] {
        archive2a_reject(
            &archive2a_zip(&[("manifest.json", b"{}".to_vec()), (name, b"{}".to_vec())]),
            ArchiveError::DuplicateEntry,
        );
    }
    let valid = archive2a_bundle(archive2a_native());
    let central = archive2a_central(&valid);
    for mode in [0o120777_u32, 0o010600, 0o020600, 0o140600] {
        let mut changed = valid.clone();
        changed[central + 38..central + 42].copy_from_slice(&(mode << 16).to_le_bytes());
        archive2a_reject(&changed, ArchiveError::SpecialFile);
    }

    for name in [
        "receipts/CON.json",
        "receipts/NUL.json",
        "receipts/COM1.json",
        "receipts/a.json.",
        "receipts/a%2e.json",
        "receipts/a：b.json",
    ] {
        archive2a_reject(
            &archive2a_zip(&[(name, b"{}".to_vec())]),
            ArchiveError::Path,
        );
    }
    for flag in [0x10_u32, 0x40, 0x400] {
        let mut changed = valid.clone();
        changed[central + 38..central + 42]
            .copy_from_slice(&((0o100600 << 16) | flag).to_le_bytes());
        archive2a_reject(&changed, ArchiveError::SpecialFile);
    }
}

#[test]
fn ci_admission_archive_truncation_crc_and_directory_local_name_conflict_are_rejected() {
    let valid = archive2a_bundle(archive2a_native());
    for cut in [1, 10, 22] {
        archive2a_reject(&valid[..valid.len() - cut], ArchiveError::ZipStructure);
    }
    let mut crc = valid.clone();
    crc[30 + "manifest.json".len()] ^= 1;
    archive2a_reject(&crc, ArchiveError::Checksum);
    let mut name = valid.clone();
    name[30] = b'X';
    archive2a_reject(&name, ArchiveError::ZipStructure);

    let central = archive2a_central(&valid);
    let old = u32::from_le_bytes(valid[central + 20..central + 24].try_into().unwrap());
    let mut overlapping = valid.clone();
    for offset in [18, 22, central + 20, central + 24] {
        overlapping[offset..offset + 4].copy_from_slice(&(old + 1).to_le_bytes());
    }
    let entered = std::cell::Cell::new(false);
    let result = archive::inspect_with_decoder(
        &overlapping,
        &ArchiveDigest::sha256_bytes(&overlapping),
        |_, _| {
            entered.set(true);
            Err(ArchiveError::NativeReceipt)
        },
    );
    assert_eq!(result.unwrap_err(), ArchiveError::ZipStructure);
    assert!(
        !entered.get(),
        "overlapping checked local/data spans must fail before decoding"
    );
}

#[test]
fn ci_admission_archive_declared_expansion_and_ratio_are_checked_before_decoder() {
    let valid = archive2a_bundle(archive2a_native());
    let central = archive2a_central(&valid);
    for (size, expected) in [
        (64 * 1024 * 1024_u32 + 1, ArchiveError::ExpandedSize),
        (8 * 1024 * 1024, ArchiveError::ExpansionRatio),
    ] {
        let mut changed = valid.clone();
        changed[central + 24..central + 28].copy_from_slice(&size.to_le_bytes());
        let entered = std::cell::Cell::new(false);
        let actual = archive::inspect_with_decoder(
            &changed,
            &ArchiveDigest::sha256_bytes(&changed),
            |_, _| {
                entered.set(true);
                Err(ArchiveError::NativeReceipt)
            },
        );
        assert_eq!(actual.unwrap_err(), expected);
        assert!(!entered.get());
    }

    let compressed = archive2a_deflate(b"hello");
    assert_eq!(
        archive::decode_deflate_exact(&compressed, 5, 5).unwrap(),
        b"hello"
    );
    assert_eq!(
        archive::decode_deflate_exact(&compressed, 4, 5),
        Err(ArchiveError::ExpandedSize)
    );
    assert_eq!(
        archive::decode_deflate_exact(&compressed, 5, 4),
        Err(ArchiveError::ExpandedSize)
    );
    assert_eq!(
        archive::decode_deflate_exact(&compressed, 6, 6),
        Err(ArchiveError::Checksum)
    );
    assert_eq!(
        archive::decode_deflate_exact(&compressed[..compressed.len() - 1], 5, 5),
        Err(ArchiveError::Checksum)
    );
    let mut trailing = compressed;
    trailing.push(0);
    assert_eq!(
        archive::decode_deflate_exact(&trailing, 5, 5),
        Err(ArchiveError::Checksum)
    );
}

#[test]
fn ci_admission_archive_exact_manifest_inventory_and_member_digest_are_mandatory() {
    let native = archive2a_native();
    let valid = json!({"schemaVersion":1,"entries":[{"path":"receipts/verification.json","role":"native_verification_evidence","bytes":native.len(),"digest":ArchiveDigest::sha256_bytes(&native)}]});
    for (key, value, expected) in [
        ("schemaVersion", json!(2), ArchiveError::Manifest),
        ("trusted", json!(true), ArchiveError::Manifest),
    ] {
        let mut m = valid.clone();
        m[key] = value;
        archive2a_reject(
            &archive2a_zip(&[
                ("manifest.json", serde_json::to_vec(&m).unwrap()),
                ("receipts/verification.json", native.clone()),
            ]),
            expected,
        );
    }
    let duplicate_nested = serde_json::to_string(&valid).unwrap().replacen(
        &format!("\"bytes\":{}", native.len()),
        &format!("\"bytes\":{},\"bytes\":{}", native.len(), native.len()),
        1,
    );
    archive2a_reject(
        &archive2a_zip(&[
            ("manifest.json", duplicate_nested.into_bytes()),
            ("receipts/verification.json", native.clone()),
        ]),
        ArchiveError::Manifest,
    );
    let mut bad_digest = valid.clone();
    bad_digest["entries"][0]["digest"] = json!(ArchiveDigest::sha256_bytes(b"different"));
    archive2a_reject(
        &archive2a_zip(&[
            ("manifest.json", serde_json::to_vec(&bad_digest).unwrap()),
            ("receipts/verification.json", native.clone()),
        ]),
        ArchiveError::EntryDigest,
    );
    archive2a_reject(
        &archive2a_zip(&[
            ("manifest.json", serde_json::to_vec(&valid).unwrap()),
            ("receipts/verification.json", native),
            ("extra.json", b"{}".to_vec()),
        ]),
        ArchiveError::Manifest,
    );
    archive2a_reject(
        &archive2a_zip(&[("other-manifest.json", b"{}".to_vec())]),
        ArchiveError::Manifest,
    );

    let native = archive2a_native();
    let entry = json!({"path":"receipts/verification.json","role":"native_verification_evidence","bytes":native.len(),"digest":ArchiveDigest::sha256_bytes(&native)});
    let duplicated = json!({"schemaVersion":1,"entries":[entry.clone(),entry]});
    archive2a_reject(
        &archive2a_zip(&[
            ("manifest.json", serde_json::to_vec(&duplicated).unwrap()),
            ("receipts/verification.json", native),
        ]),
        ArchiveError::Manifest,
    );
}

#[test]
fn ci_admission_archive_native_failure_timeout_truncation_and_accounting_are_not_success() {
    let original: Value = serde_json::from_slice(&archive2a_native()).unwrap();
    for pointer in [
        "/receipt/results/0/passed",
        "/receipt/executionRecords/0/passed",
        "/receipt/executionRecords/0/timedOut",
        "/receipt/results/0/timedOut",
        "/receipt/results/0/outputTruncated",
        "/receipt/executionRecords/0/stderrTruncated",
    ] {
        let mut changed = original.clone();
        *changed.pointer_mut(pointer).unwrap() = json!(!pointer.ends_with("passed"));
        changed["receiptDigest"] =
            json!(cockpit_protocol::digest_json(&changed["receipt"]).unwrap());
        archive2a_reject(
            &archive2a_bundle(serde_json::to_vec(&changed).unwrap()),
            ArchiveError::NativeReceipt,
        );
    }
    for pointer in [
        "/receipt/nodesPlanned",
        "/receipt/nodesExecuted",
        "/receipt/processesSpawned",
    ] {
        let mut changed = original.clone();
        *changed.pointer_mut(pointer).unwrap() = json!(2);
        changed["receiptDigest"] =
            json!(cockpit_protocol::digest_json(&changed["receipt"]).unwrap());
        archive2a_reject(
            &archive2a_bundle(serde_json::to_vec(&changed).unwrap()),
            ArchiveError::NativeReceipt,
        );
    }

    for (field, invalid) in [
        ("exitCode", json!(1)),
        ("exitCode", Value::Null),
        ("terminationSignal", json!(15)),
        ("spawned", json!(false)),
        ("stdoutTruncated", json!(true)),
        ("timeoutSeconds", json!(0)),
        ("deadlineMs", json!(0)),
        ("elapsedMs", json!(900001)),
        ("stdout", json!("ff")),
        ("stderr", json!("nothex")),
        ("commandDigest", json!("sha256:bad")),
    ] {
        let mut changed = original.clone();
        changed["receipt"]["executionRecords"][0][field] = invalid;
        changed["receiptDigest"] =
            json!(cockpit_protocol::digest_json(&changed["receipt"]).unwrap());
        archive2a_reject(
            &archive2a_bundle(serde_json::to_vec(&changed).unwrap()),
            ArchiveError::NativeReceipt,
        );
    }
    for (field, invalid) in [
        ("schemaVersion", json!(2)),
        ("advisoryOnly", json!(false)),
        ("confidence", json!("unknown")),
        ("unknowns", json!(["forged_complete_cost"])),
        (
            "repositoryId",
            json!(ArchiveDigest::sha256_bytes(b"foreign-repository")),
        ),
        (
            "runtimeDigest",
            json!(ArchiveDigest::sha256_bytes(b"foreign-runtime")),
        ),
        ("nodesExecuted", json!(2)),
        ("elapsedMs", json!(44081)),
        ("providerAuthenticated", json!(true)),
    ] {
        let mut changed = original.clone();
        changed["receipt"]["costObservation"][field] = invalid;
        changed["receiptDigest"] =
            json!(cockpit_protocol::digest_json(&changed["receipt"]).unwrap());
        archive2a_reject(
            &archive2a_bundle(serde_json::to_vec(&changed).unwrap()),
            ArchiveError::NativeReceipt,
        );
    }
    for (pointer, invalid) in [
        ("/receipt/results/0/state", json!("fresh")),
        ("/receipt/results/0/reason", json!("fresh_exact_binding")),
        ("/receipt/planReceipt/stage", json!("unknown_stage")),
        (
            "/receipt/planReceipt/reusedNodes",
            json!(["project-command-0"]),
        ),
        (
            "/receipt/planReceipt/sharedNodes",
            json!(["project-command-0"]),
        ),
        ("/receipt/planReceipt/savedExecutions", json!(1)),
    ] {
        let mut changed = original.clone();
        *changed.pointer_mut(pointer).unwrap() = invalid;
        changed["receiptDigest"] =
            json!(cockpit_protocol::digest_json(&changed["receipt"]).unwrap());
        archive2a_reject(
            &archive2a_bundle(serde_json::to_vec(&changed).unwrap()),
            ArchiveError::NativeReceipt,
        );
    }
    for pointer in ["", "/receipt", "/receipt/planReceipt"] {
        let mut changed = original.clone();
        changed.pointer_mut(pointer).unwrap()["qualityGateReceipt"] = json!({"passed":true});
        changed["receiptDigest"] =
            json!(cockpit_protocol::digest_json(&changed["receipt"]).unwrap());
        archive2a_reject(
            &archive2a_bundle(serde_json::to_vec(&changed).unwrap()),
            ArchiveError::NativeReceipt,
        );
    }
    for invalid_version in ["", "1", "v1.0.1", "01.0.1", "1.0.1-01", "1.0.1+"] {
        let mut changed = original.clone();
        changed["runtimeVersion"] = json!(invalid_version);
        changed["receipt"]["runtimeVersion"] = json!(invalid_version);
        changed["receipt"]["costObservation"]["runtimeVersion"] = json!(invalid_version);
        changed["receiptDigest"] =
            json!(cockpit_protocol::digest_json(&changed["receipt"]).unwrap());
        archive2a_reject(
            &archive2a_bundle(serde_json::to_vec(&changed).unwrap()),
            ArchiveError::NativeReceipt,
        );
    }
}

#[test]
fn ci_admission_archive_receipt_digest_and_identity_mismatch_are_rejected() {
    let original: Value = serde_json::from_slice(&archive2a_native()).unwrap();
    for key in [
        "workItemId",
        "repositoryId",
        "runtimeVersion",
        "runtimeDigest",
    ] {
        let mut changed = original.clone();
        changed[key] = json!("different");
        archive2a_reject(
            &archive2a_bundle(serde_json::to_vec(&changed).unwrap()),
            ArchiveError::NativeReceipt,
        );
    }
    let mut changed = original;
    changed["receiptDigest"] = json!(ArchiveDigest::sha256_bytes(b"different"));
    archive2a_reject(
        &archive2a_bundle(serde_json::to_vec(&changed).unwrap()),
        ArchiveError::NativeReceipt,
    );
}

#[test]
fn ci_admission_archive_aggregate_expansion_and_node_claim_limits_are_not_ignored() {
    let mut raw = archive2a_zip(&[
        ("a.json", vec![0]),
        ("b.json", vec![0]),
        ("c.json", vec![0]),
    ]);
    let central = archive2a_central(&raw);
    for index in 0..3 {
        let start = central + index * (46 + "a.json".len());
        raw[start + 24..start + 28].copy_from_slice(&(64 * 1024 * 1024_u32).to_le_bytes());
    }
    archive2a_reject(&raw, ArchiveError::ExpandedSize);
    let mut envelope: Value = serde_json::from_slice(&archive2a_native()).unwrap();
    let result = envelope["receipt"]["results"][0].clone();
    envelope["receipt"]["results"] = Value::Array(vec![result; 4097]);
    envelope["receiptDigest"] = json!(cockpit_protocol::digest_json(&envelope["receipt"]).unwrap());
    archive2a_reject(
        &archive2a_bundle(serde_json::to_vec(&envelope).unwrap()),
        ArchiveError::NodeLimit,
    );

    let exact = archive2a_bundle(archive2a_claims_native(4096, "exact"));
    let parsed =
        archive::inspect_untrusted_evidence_archive(&exact, &ArchiveDigest::sha256_bytes(&exact))
            .unwrap();
    assert_eq!(parsed.receipts[0].receipt.results.len(), 4096);
    let aggregate = archive2a_bundle_encoded(
        &[
            ("receipts/a.json", archive2a_claims_native(2048, "a")),
            ("receipts/b.json", archive2a_claims_native(2048, "b")),
        ],
        false,
        None,
    );
    assert_eq!(
        archive::inspect_untrusted_evidence_archive(
            &aggregate,
            &ArchiveDigest::sha256_bytes(&aggregate)
        )
        .unwrap()
        .receipts
        .len(),
        2
    );
    let overflow = archive2a_bundle_encoded(
        &[
            ("receipts/a.json", archive2a_claims_native(2048, "a")),
            ("receipts/b.json", archive2a_claims_native(2049, "b")),
        ],
        false,
        None,
    );
    archive2a_reject(&overflow, ArchiveError::NodeLimit);
    let mut counter: Value = serde_json::from_slice(&archive2a_native()).unwrap();
    counter["receipt"]["nodesPlanned"] = json!(u64::MAX);
    counter["receiptDigest"] = json!(cockpit_protocol::digest_json(&counter["receipt"]).unwrap());
    archive2a_reject(
        &archive2a_bundle(serde_json::to_vec(&counter).unwrap()),
        ArchiveError::NodeLimit,
    );
}

#[test]
fn ci_admission_archive_duplicate_json_missing_records_and_producer_reuse_remain_rejected() {
    let original = String::from_utf8(archive2a_native()).unwrap();
    let duplicate = original.replacen("\"passed\":true", "\"passed\":true,\"passed\":true", 1);
    assert_ne!(original, duplicate);
    archive2a_reject(
        &archive2a_bundle(duplicate.into_bytes()),
        ArchiveError::NativeReceipt,
    );
    let parsed: Value = serde_json::from_str(&original).unwrap();
    let retention = json!({"schemaVersion":1,"repositoryId":parsed["repositoryId"],
        "workItemId":parsed["workItemId"],"createdAt":parsed["createdAt"],
        "retention":{"classification":"internal","persistence":"full_capture",
            "retentionDays":30,"expiresAt":null,"disposalAction":"retain"}});
    let policy: cockpit_protocol::EvidenceRetentionPolicy =
        serde_json::from_value(retention.clone()).unwrap();
    assert!(cockpit_protocol::validate_evidence_retention(&policy.retention).is_ok());
    let mut with_retention = parsed.clone();
    with_retention["retention"] = retention.clone();
    let raw_with_retention = archive2a_bundle(serde_json::to_vec(&with_retention).unwrap());
    let inspected_with_retention = archive::inspect_untrusted_evidence_archive(
        &raw_with_retention,
        &ArchiveDigest::sha256_bytes(&raw_with_retention),
    )
    .unwrap();
    assert_eq!(inspected_with_retention.receipts.len(), 1);
    assert_eq!(
        inspected_with_retention.receipts[0].retention,
        Some(retention.clone())
    );
    for (pointer, invalid) in [
        ("/retention/schemaVersion", json!(2)),
        ("/retention/workItemId", json!("WI-FOREIGN")),
        (
            "/retention/repositoryId",
            json!(ArchiveDigest::sha256_bytes(b"foreign-retention")),
        ),
        ("/retention/createdAt", json!("not-a-timestamp")),
        ("/retention/retention/retentionDays", json!(0)),
        ("/retention/retention/retentionDays", json!(u64::MAX)),
        ("/retention/retention/persistence", json!("digest_only")),
        (
            "/retention/retention/classification",
            json!("secret_prohibited"),
        ),
        ("/retention/retention/disposalAction", json!("")),
    ] {
        let mut changed = with_retention.clone();
        *changed.pointer_mut(pointer).unwrap() = invalid;
        archive2a_reject(
            &archive2a_bundle(serde_json::to_vec(&changed).unwrap()),
            ArchiveError::NativeReceipt,
        );
    }
    let mut unknown_retention = with_retention;
    unknown_retention["retention"]["retention"]["providerAuthenticated"] = json!(true);
    archive2a_reject(
        &archive2a_bundle(serde_json::to_vec(&unknown_retention).unwrap()),
        ArchiveError::NativeReceipt,
    );
    let duplicate_retention = serde_json::to_string(&retention).unwrap().replacen(
        "\"persistence\":\"full_capture\"",
        "\"persistence\":\"full_capture\",\"persistence\":\"full_capture\"",
        1,
    );
    let deep_duplicate =
        original.replacen('{', &format!("{{\"retention\":{duplicate_retention},"), 1);
    archive2a_reject(
        &archive2a_bundle(deep_duplicate.into_bytes()),
        ArchiveError::NativeReceipt,
    );
    let mut missing: Value = serde_json::from_str(&original).unwrap();
    missing["receipt"]
        .as_object_mut()
        .unwrap()
        .remove("executionRecords");
    missing["receiptDigest"] = json!(cockpit_protocol::digest_json(&missing["receipt"]).unwrap());
    archive2a_reject(
        &archive2a_bundle(serde_json::to_vec(&missing).unwrap()),
        ArchiveError::NativeReceipt,
    );
    let mut reused: Value = serde_json::from_str(&original).unwrap();
    reused["receipt"]["results"][0]["reused"] = json!(true);
    reused["receiptDigest"] = json!(cockpit_protocol::digest_json(&reused["receipt"]).unwrap());
    archive2a_reject(
        &archive2a_bundle(serde_json::to_vec(&reused).unwrap()),
        ArchiveError::NativeReceipt,
    );

    let deep = format!("{}0{}", "[".repeat(65), "]".repeat(65));
    let deep = original.replacen('{', &format!("{{\"retention\":{deep},"), 1);
    archive2a_reject(
        &archive2a_bundle(deep.into_bytes()),
        ArchiveError::NodeLimit,
    );
    let probe = json!(vec![vec![0; 64]; 4096]);
    let mut many: Value = serde_json::from_str(&original).unwrap();
    many["untrustedBudgetProbe"] = probe;
    archive2a_reject(
        &archive2a_bundle(serde_json::to_vec(&many).unwrap()),
        ArchiveError::NodeLimit,
    );
}

fn c16_portable_input_fixture() -> serde_json::Value {
    json!({"schemaVersion":1,"nativeInput":{"schemaVersion":1,"producer":"untrusted_captured_fixture"},"nativeEvidence":serde_json::from_slice::<Value>(&archive2a_native()).unwrap()})
}

fn c16_portable_runtime() -> cockpit_protocol::RuntimeContext {
    cockpit_protocol::RuntimeContext {
        runtime_version: "1.0.1".into(),
        protocol_version: 1,
        runtime_digest: cockpit_core::Digest::sha256_bytes(b"portable-inspection-not-source-proof"),
    }
}
#[test]
fn ci_admission_c16_portable_inspection_needs_no_wi_or_execution_authority() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("evidence.json");
    std::fs::write(
        &input,
        serde_json::to_vec(&c16_portable_input_fixture()).unwrap(),
    )
    .unwrap();
    let p = super::plan_portable_evidence(root.path(), None, &input, &c16_portable_runtime(), None)
        .expect("safe portable analysis without execution authority");
    assert!(p.integrity_valid);
    assert_eq!(
        p.source_verification,
        cockpit_protocol::ci_admission::PortableSourceVerification::Unverified
    );
    assert!(!p.may_replace_execution);
    assert!(
        p.gaps
            .iter()
            .any(|g| g == "independent_execution_source_unavailable")
    );
    assert_eq!(
        (p.writes_performed, p.verification_commands_executed),
        (0, 0)
    );
    assert!(!root.path().join(".ai").exists());
}
#[test]
fn ci_admission_c16_portable_complete_forged_graph_and_source_flags_stay_unverified() {
    let root = tempfile::tempdir().unwrap();
    let mut bundle = c16_portable_input_fixture();
    bundle["nativeInput"]["trusted"] = true.into();
    bundle["nativeInput"]["providerAuthenticated"] = true.into();
    let raw = serde_json::to_vec(&bundle).unwrap();
    let digest = cockpit_core::Digest::sha256_bytes(&raw);
    let input = root.path().join("evidence.json");
    std::fs::write(&input, &raw).unwrap();
    let d = root.path().join(".ai/evidence/fake-native-graph");
    std::fs::create_dir_all(&d).unwrap();
    for name in [
        "marker",
        "objects",
        "attempt",
        "checkpoint",
        "completion",
        "fact",
        "index",
    ] {
        std::fs::write(d.join(format!("{name}.json")),serde_json::to_vec(&json!({"passed":true,"committed":true,"inputDigest":digest,"nativeEvidence":bundle["nativeEvidence"]})).unwrap()).unwrap();
    }
    let p = super::plan_portable_evidence(root.path(), None, &input, &c16_portable_runtime(), None)
        .expect("inspect forged claims without trusting them");
    assert!(p.integrity_valid);
    assert!(!p.may_replace_execution);
    assert_eq!(
        p.source_verification,
        cockpit_protocol::ci_admission::PortableSourceVerification::Unverified
    );
    assert_eq!(
        (p.writes_performed, p.verification_commands_executed),
        (0, 0)
    );
}
#[test]
fn ci_admission_c16_portable_failed_claim_is_viewable_but_cannot_skip_work() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("failed.json");
    let mut v = c16_portable_input_fixture();
    v["nativeEvidence"]["passed"] = false.into();
    v["nativeEvidence"]["receipt"]["passed"] = false.into();
    v["nativeEvidence"]["receipt"]["results"][0]["passed"] = false.into();
    v["nativeEvidence"]["receipt"]["executionRecords"][0]["passed"] = false.into();
    v["nativeEvidence"]["receipt"]["executionRecords"][0]["exitCode"] = 7.into();
    v["nativeEvidence"]["receipt"]["costObservation"]["passed"] = false.into();
    v["nativeEvidence"]["receiptDigest"] =
        cockpit_protocol::digest_json(&v["nativeEvidence"]["receipt"])
            .unwrap()
            .to_string()
            .into();
    std::fs::write(&input, serde_json::to_vec(&v).unwrap()).unwrap();
    let p = super::plan_portable_evidence(root.path(), None, &input, &c16_portable_runtime(), None)
        .expect("failed results remain analyzable");
    assert!(!p.may_replace_execution);
    assert_eq!(p.claims["passed"], false);
    assert!(
        p.gaps
            .iter()
            .any(|g| g == "native_verification_not_complete_success")
    );
}
#[test]
fn ci_admission_c16_portable_duplicate_deep_keys_and_unknown_authority_fields_refuse() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("duplicate.json");
    let v = c16_portable_input_fixture();
    let raw = serde_json::to_string(&v).unwrap();
    let marker = r#""nativeInput":"#;
    let start = raw.find(marker).unwrap() + marker.len();
    let mut raw = raw;
    let close = raw[start..].find('}').unwrap() + start;
    raw.insert_str(close, r#","duplicate":1,"duplicate":2"#);
    std::fs::write(&input, raw).unwrap();
    assert!(
        super::plan_portable_evidence(root.path(), None, &input, &c16_portable_runtime(), None)
            .is_err()
    );
    let mut authority = v;
    authority["sourceVerified"] = true.into();
    std::fs::write(&input, serde_json::to_vec(&authority).unwrap()).unwrap();
    assert!(
        super::plan_portable_evidence(root.path(), None, &input, &c16_portable_runtime(), None)
            .is_err()
    );
}

#[test]
fn ci_admission_c16_portable_view_rejects_nonregular_and_oversize_before_read() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let runtime = c16_portable_runtime();
    assert!(super::plan_portable_evidence(root, None, root, &runtime, None).is_err());
    let input = root.join("oversize.json");
    let file = std::fs::File::create(&input).unwrap();
    file.set_len(super::MAX_PORTABLE_INPUT_BYTES + 1).unwrap();
    let error = super::plan_portable_evidence(root, None, &input, &runtime, None).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("portable_input_not_bounded_regular_file")
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let target = root.join("real.json");
        std::fs::write(
            &target,
            serde_json::to_vec(&c16_portable_input_fixture()).unwrap(),
        )
        .unwrap();
        let link = root.join("link.json");
        symlink(&target, &link).unwrap();
        let error = super::plan_portable_evidence(root, None, &link, &runtime, None).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("portable_input_not_bounded_regular_file")
        );
        let fifo = root.join("fifo.json");
        let path = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        let error = super::plan_portable_evidence(root, None, &fifo, &runtime, None).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("portable_input_not_bounded_regular_file")
        );
    }
}

#[test]
fn ci_admission_c16_portable_plan_digest_binds_exact_input_and_runtime() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("evidence.json");
    let raw = serde_json::to_vec(&c16_portable_input_fixture()).unwrap();
    std::fs::write(&input, &raw).unwrap();
    let runtime = c16_portable_runtime();
    let first = super::plan_portable_evidence(root.path(), None, &input, &runtime, None).unwrap();
    assert_eq!(first.input_digest, cockpit_core::Digest::sha256_bytes(&raw));
    let same = super::plan_portable_evidence(root.path(), None, &input, &runtime, None).unwrap();
    assert_eq!(first.plan_digest, same.plan_digest);
    let mut different_runtime = runtime.clone();
    different_runtime.runtime_digest =
        cockpit_core::Digest::sha256_bytes(b"another actual Runtime");
    let changed =
        super::plan_portable_evidence(root.path(), None, &input, &different_runtime, None).unwrap();
    assert_ne!(first.plan_digest, changed.plan_digest);
    let mut raw_with_space = raw;
    raw_with_space.push(b'\n');
    std::fs::write(&input, raw_with_space).unwrap();
    let changed = super::plan_portable_evidence(root.path(), None, &input, &runtime, None).unwrap();
    assert_ne!(first.input_digest, changed.input_digest);
    assert_ne!(first.plan_digest, changed.plan_digest);
    assert!(changed.integrity_valid);
    assert!(!root.path().join(".ai").exists());
}

fn c18_portable_archive_fixture() -> Vec<u8> {
    let mut raw = serde_json::to_vec(&c16_portable_input_fixture()).unwrap();
    raw.push(b'\n');
    raw
}

fn c18_portable_archive_reject(raw: &[u8], portable: &[u8], expected: ArchiveError) {
    let result = archive::inspect_untrusted_portable_archive(
        raw,
        &ArchiveDigest::sha256_bytes(raw),
        &ArchiveDigest::sha256_bytes(portable),
    );
    assert_eq!(result.unwrap_err(), expected);
}

#[test]
fn ci_admission_c18_portable_archive_preserves_single_member_for_each_supported_encoding() {
    let portable = c18_portable_archive_fixture();
    for deflate in [false, true] {
        for descriptor in [None, Some(false), Some(true)] {
            let raw = archive2a_zip_encoded(
                &[("portable-native-evidence.json", portable.clone())],
                deflate,
                descriptor,
            );
            let inspected = archive::inspect_untrusted_portable_archive(
                &raw,
                &ArchiveDigest::sha256_bytes(&raw),
                &ArchiveDigest::sha256_bytes(&portable),
            )
            .expect("strict single-file portable evidence inspection");
            assert_eq!(inspected.archive_digest, ArchiveDigest::sha256_bytes(&raw));
            assert_eq!(
                inspected.portable_digest,
                ArchiveDigest::sha256_bytes(&portable)
            );
            assert_eq!(inspected.portable_raw, portable);
            assert_eq!(
                archive::inspect_untrusted_evidence_archive(
                    &raw,
                    &ArchiveDigest::sha256_bytes(&raw)
                )
                .unwrap_err(),
                ArchiveError::Manifest
            );
        }
    }
    let legacy = archive2a_bundle(archive2a_native());
    assert!(
        archive::inspect_untrusted_evidence_archive(&legacy, &ArchiveDigest::sha256_bytes(&legacy))
            .is_ok()
    );
}

#[test]
fn ci_admission_c18_portable_archive_binds_archive_and_exact_portable_byte_digests() {
    let portable = c18_portable_archive_fixture();
    let raw = archive2a_zip(&[("portable-native-evidence.json", portable.clone())]);
    assert_eq!(
        archive::inspect_untrusted_portable_archive(
            &raw,
            &ArchiveDigest::sha256_bytes(b"another archive"),
            &ArchiveDigest::sha256_bytes(&portable),
        )
        .unwrap_err(),
        ArchiveError::ArchiveDigest
    );
    assert_eq!(
        archive::inspect_untrusted_portable_archive(
            &raw,
            &ArchiveDigest::sha256_bytes(&raw),
            &ArchiveDigest::sha256_bytes(b"another portable packet"),
        )
        .unwrap_err(),
        ArchiveError::EntryDigest
    );
    let mut changed = portable.clone();
    changed.push(b' ');
    let changed_archive = archive2a_zip(&[("portable-native-evidence.json", changed)]);
    c18_portable_archive_reject(&changed_archive, &portable, ArchiveError::EntryDigest);
}

#[test]
fn ci_admission_c18_portable_archive_requires_only_the_exact_regular_root_member() {
    let portable = c18_portable_archive_fixture();
    for name in [
        "manifest.json",
        "PORTABLE-NATIVE-EVIDENCE.JSON",
        "nested/portable-native-evidence.json",
    ] {
        c18_portable_archive_reject(
            &archive2a_zip(&[(name, portable.clone())]),
            &portable,
            ArchiveError::Manifest,
        );
    }
    c18_portable_archive_reject(&archive2a_zip(&[]), &portable, ArchiveError::Manifest);
    c18_portable_archive_reject(
        &archive2a_zip(&[
            ("portable-native-evidence.json", portable.clone()),
            ("extra.json", b"{}".to_vec()),
        ]),
        &portable,
        ArchiveError::Manifest,
    );
    c18_portable_archive_reject(
        &archive2a_bundle(archive2a_native()),
        &portable,
        ArchiveError::Manifest,
    );
    c18_portable_archive_reject(
        &archive2a_zip(&[
            ("portable-native-evidence.json", portable.clone()),
            ("PORTABLE-NATIVE-EVIDENCE.JSON", portable.clone()),
        ]),
        &portable,
        ArchiveError::DuplicateEntry,
    );
    for name in [
        "../portable-native-evidence.json",
        "/portable-native-evidence.json",
    ] {
        c18_portable_archive_reject(
            &archive2a_zip(&[(name, portable.clone())]),
            &portable,
            ArchiveError::Path,
        );
    }
    let raw = archive2a_zip(&[("portable-native-evidence.json", portable.clone())]);
    let central = archive2a_central(&raw);
    for mode in [0o120777_u32, 0o010600, 0o020600, 0o140600] {
        let mut changed = raw.clone();
        changed[central + 38..central + 42].copy_from_slice(&(mode << 16).to_le_bytes());
        c18_portable_archive_reject(&changed, &portable, ArchiveError::SpecialFile);
    }
}

#[test]
fn ci_admission_c18_portable_archive_rejects_duplicate_json_and_invalid_native_semantics() {
    let original = c16_portable_input_fixture();
    let mut failures = Vec::new();
    let mut changed = original.clone();
    changed["schemaVersion"] = 2.into();
    failures.push(serde_json::to_vec(&changed).unwrap());
    let mut changed = original.clone();
    changed["sourceVerified"] = true.into();
    failures.push(serde_json::to_vec(&changed).unwrap());
    let mut changed = original.clone();
    changed["nativeEvidence"]["passed"] = false.into();
    failures.push(serde_json::to_vec(&changed).unwrap());
    let mut changed = original.clone();
    changed["nativeEvidence"]["receiptDigest"] = ArchiveDigest::sha256_bytes(b"other receipt")
        .to_string()
        .into();
    failures.push(serde_json::to_vec(&changed).unwrap());
    let mut changed = original;
    changed["nativeEvidence"]["receipt"]
        .as_object_mut()
        .unwrap()
        .remove("executionRecords");
    changed["nativeEvidence"]["receiptDigest"] =
        json!(cockpit_protocol::digest_json(&changed["nativeEvidence"]["receipt"]).unwrap());
    failures.push(serde_json::to_vec(&changed).unwrap());
    let mut duplicate =
        br#"{"schemaVersion":1,"nativeInput":{"nested":{"nonce":0,"nonce":1}},"nativeEvidence":"#
            .to_vec();
    duplicate.extend_from_slice(&archive2a_native());
    duplicate.push(b'}');
    failures.push(duplicate);
    let mut trailing = c18_portable_archive_fixture();
    trailing.extend_from_slice(b"{}");
    failures.push(trailing);
    for portable in failures {
        let raw = archive2a_zip(&[("portable-native-evidence.json", portable.clone())]);
        c18_portable_archive_reject(&raw, &portable, ArchiveError::NativeReceipt);
    }
}

#[test]
fn ci_admission_c18_portable_archive_keeps_checked_zip_crc_offsets_descriptors_and_stream_end() {
    let portable = c18_portable_archive_fixture();
    let valid = archive2a_zip(&[("portable-native-evidence.json", portable.clone())]);
    let central = archive2a_central(&valid);
    let eocd = valid.len() - 22;
    let mut failures = Vec::new();
    let mut count = valid.clone();
    count[eocd + 8..eocd + 12].copy_from_slice(&[65, 0, 65, 0]);
    failures.push((count, ArchiveError::DirectoryLimit));
    let mut offset = valid.clone();
    offset[eocd + 16..eocd + 20].copy_from_slice(&(u32::MAX - 2).to_le_bytes());
    failures.push((offset, ArchiveError::DirectoryBounds));
    let mut encrypted = valid.clone();
    encrypted[6] = 1;
    encrypted[central + 8] = 1;
    failures.push((encrypted, ArchiveError::UnsupportedFormat));
    let mut method = valid.clone();
    method[8] = 12;
    method[central + 10] = 12;
    failures.push((method, ArchiveError::UnsupportedFormat));
    let mut crc = valid.clone();
    crc[30 + "portable-native-evidence.json".len()] ^= 1;
    failures.push((crc, ArchiveError::Checksum));
    let mut name = valid.clone();
    name[30] = b'X';
    failures.push((name, ArchiveError::ZipStructure));
    failures.push((
        valid[..valid.len() - 1].to_vec(),
        ArchiveError::ZipStructure,
    ));
    let mut trailing = valid;
    trailing.push(0);
    failures.push((trailing, ArchiveError::ZipStructure));
    let mut descriptor = archive2a_zip_encoded(
        &[("portable-native-evidence.json", portable.clone())],
        false,
        Some(true),
    );
    descriptor[30 + "portable-native-evidence.json".len() + portable.len() + 4] ^= 1;
    failures.push((descriptor, ArchiveError::ZipStructure));
    let overlap = archive2a_zip(&[
        ("portable-native-evidence.json", portable.clone()),
        ("extra.json", b"{}".to_vec()),
    ]);
    let central = archive2a_central(&overlap);
    let mut overlap = overlap;
    for offset in [18, 22, central + 20, central + 24] {
        overlap[offset..offset + 4].copy_from_slice(&((portable.len() + 1) as u32).to_le_bytes());
    }
    failures.push((overlap, ArchiveError::ZipStructure));
    let deflated = archive2a_zip_encoded(
        &[("portable-native-evidence.json", portable.clone())],
        true,
        None,
    );
    let central = archive2a_central(&deflated);
    let compressed = u32::from_le_bytes(deflated[central + 20..central + 24].try_into().unwrap());
    let end = 30 + "portable-native-evidence.json".len() + compressed as usize;
    let mut tail = archive2a_insert_first(&deflated, end, &[0]);
    let central = archive2a_central(&tail);
    tail[18..22].copy_from_slice(&(compressed + 1).to_le_bytes());
    tail[central + 20..central + 24].copy_from_slice(&(compressed + 1).to_le_bytes());
    failures.push((tail, ArchiveError::Checksum));
    for (raw, expected) in failures {
        c18_portable_archive_reject(&raw, &portable, expected);
    }
}

#[test]
fn ci_admission_c18_portable_archive_retains_raw_expansion_ratio_and_json_budgets() {
    let portable = c18_portable_archive_fixture();
    {
        let oversized = vec![0_u8; archive::MAX_EVIDENCE_ARCHIVE_BYTES as usize + 1];
        assert_eq!(
            archive::inspect_untrusted_portable_archive(
                &oversized,
                &ArchiveDigest::sha256_bytes(b"must reject raw size before hashing"),
                &ArchiveDigest::sha256_bytes(&portable),
            )
            .unwrap_err(),
            ArchiveError::RawSize
        );
    }
    let valid = archive2a_zip(&[("portable-native-evidence.json", portable.clone())]);
    let central = archive2a_central(&valid);
    for (expanded, expected) in [
        (64 * 1024 * 1024_u32 + 1, ArchiveError::ExpandedSize),
        (
            portable.len() as u32 * 100 + 1,
            ArchiveError::ExpansionRatio,
        ),
    ] {
        let mut changed = valid.clone();
        changed[central + 24..central + 28].copy_from_slice(&expanded.to_le_bytes());
        c18_portable_archive_reject(&changed, &portable, expected);
    }
    let aggregate = archive2a_zip(&[
        ("portable-native-evidence.json", portable.clone()),
        ("extra-a.json", b"{}".to_vec()),
        ("extra-b.json", b"{}".to_vec()),
    ]);
    let mut position = archive2a_central(&aggregate);
    let mut aggregate = aggregate;
    for size in [64 * 1024 * 1024_u32, 64 * 1024 * 1024, 1] {
        aggregate[position + 24..position + 28].copy_from_slice(&size.to_le_bytes());
        let length = usize::from(u16::from_le_bytes(
            aggregate[position + 28..position + 30].try_into().unwrap(),
        ));
        position += 46 + length;
    }
    c18_portable_archive_reject(&aggregate, &portable, ArchiveError::ExpandedSize);
    let mut deep = json!(null);
    for _ in 0..66 {
        deep = json!([deep]);
    }
    let mut depth = c16_portable_input_fixture();
    depth["nativeInput"] = deep;
    let mut array = c16_portable_input_fixture();
    array["nativeInput"] = json!({"items":vec![0;4097]});
    let mut nodes = c16_portable_input_fixture();
    nodes["nativeInput"] = json!({"rows":vec![vec![0;4096];64]});
    for packet in [depth, array, nodes] {
        let portable = serde_json::to_vec(&packet).unwrap();
        let raw = archive2a_zip(&[("portable-native-evidence.json", portable.clone())]);
        c18_portable_archive_reject(&raw, &portable, ArchiveError::NodeLimit);
    }
}
