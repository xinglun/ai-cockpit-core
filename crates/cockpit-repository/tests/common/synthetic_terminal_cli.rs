use super::synthetic_promotion_documents::{PromotionDocumentFixture, WORK_ITEM, fixture};
use cockpit_core::Digest;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Abandoned,
    Direct,
    FinalReport,
    PostClose,
    PreClose,
    SeparateBase,
    Superseded,
    ConfirmedRecovery,
    HistoricalRecovery,
    InvalidRecovery,
    RetriedRecovery,
    MissingFinalization,
    SelfTerminal,
}

fn document(value: &Value) -> String {
    format!("{}\n", serde_json::to_string_pretty(value).unwrap())
}

fn digest(value: &Value) -> String {
    cockpit_protocol::digest_json(value).unwrap().to_string()
}

fn read(fixture: &PromotionDocumentFixture, path: &str) -> Value {
    serde_json::from_str(&fixture.files[Path::new(path)]).unwrap()
}

fn put(fixture: &mut PromotionDocumentFixture, path: &str, value: &Value) {
    fixture.files.insert(PathBuf::from(path), document(value));
}

fn short_digest(value: &Value) -> String {
    digest(value).strip_prefix("sha256:").unwrap().to_owned()
}

fn set_head(close: &mut Value, path: &str, receipt: &Value, sequence: u32) {
    close["resourceFinalizationHeadDigest"] = json!(digest(receipt));
    close["resourceFinalizationHeadPath"] = json!(path);
    close["resourceFinalizationSequence"] = json!(sequence);
    let mut references = close["finalReport"]["bindings"]["evidenceRefs"].clone();
    references.as_array_mut().unwrap().push(json!(path));
    close["structuredDecision"]["evidenceRefs"] = references;
}

fn write_transition(
    fixture: &mut PromotionDocumentFixture,
    stem: &str,
    sequence: u32,
    predecessor: &Value,
    receipt: &Value,
) -> String {
    let record = json!({
        "schemaVersion": 1, "transitionId": format!("synthetic-terminal-step-{sequence}"),
        "sequence": sequence, "predecessorReceiptDigest": digest(predecessor), "receipt": receipt,
    });
    let path = format!("{stem}.{}.json", short_digest(&record));
    put(fixture, &path, &record);
    path
}

pub fn materialize(variant: Variant) -> PromotionDocumentFixture {
    use Variant::*;
    let mut fixture = fixture();
    let references = fixture.write_report["terminalEvidence"].clone();
    let archive = references["archive"].as_str().unwrap();
    let verification = references["verification"].as_str().unwrap();
    let close_path = references["close"].as_str().unwrap();
    let original_finalization = references["finalization"].as_str().unwrap();
    let stem = format!(".ai/decisions/{WORK_ITEM}.finalize");
    let root_path = format!("{stem}.json");
    let mut close = read(&fixture, close_path);
    let mut root = read(&fixture, &root_path);
    let transitions = fixture
        .files
        .iter()
        .filter_map(|(path, contents)| {
            let path = path.to_str().unwrap();
            if path.starts_with(&format!("{stem}.")) && path != root_path {
                Some((
                    path.to_owned(),
                    serde_json::from_str::<Value>(contents).unwrap(),
                ))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    let (merge_path, step) = transitions
        .iter()
        .find(|(_, step)| step["sequence"] == 1)
        .unwrap();
    let mut merge = step["receipt"].clone();
    let mut cleanup = read(&fixture, original_finalization)["receipt"].clone();
    let mut finalization = Some(original_finalization.to_owned());
    let mut recovery = None;
    match variant {
        Direct | Abandoned | PostClose | PreClose | Superseded => {
            for (path, _) in &transitions {
                fixture.files.remove(Path::new(path)).unwrap();
            }
        }
        _ => {}
    }
    match variant {
        Direct | Abandoned => {
            let mut receipt = cleanup;
            if variant == Direct {
                receipt["before"]["pullRequest"] = json!("merged");
            } else {
                receipt["before"]["pullRequest"] = json!("unmerged");
                receipt["after"]["pullRequest"] = json!("unmerged");
                receipt["pullRequest"]["mergeCommit"] = Value::Null;
                receipt["result"]["disposition"] = json!("abandoned");
                receipt["result"]["failureCodes"] = json!(["unmerged_pull_request"]);
            }
            put(&mut fixture, &root_path, &receipt);
            set_head(&mut close, &root_path, &receipt, 0);
            finalization = Some(root_path.clone());
        }
        FinalReport => {
            close["structuredDecision"]["evidenceRefs"] = json!([merge_path]);
        }
        PostClose | PreClose => {
            put(&mut fixture, &root_path, &merge);
            let appended = write_transition(&mut fixture, &stem, 1, &merge, &cleanup);
            if variant == PostClose {
                set_head(&mut close, &root_path, &merge, 0);
                finalization = Some(root_path.clone());
            } else {
                set_head(&mut close, &appended, &cleanup, 1);
                close["humanDecision"] = json!("confirmed");
                close["structuredDecision"]["decision"] = json!("confirmed");
                close["structuredDecision"]["evidenceRefs"] = json!([verification]);
                fixture
                    .files
                    .extend(fixture.expected_documents.iter().map(|(path, contents)| {
                        (
                            path.clone(),
                            contents.replace(original_finalization, &root_path),
                        )
                    }));
                finalization = Some(appended);
            }
        }
        SeparateBase | SelfTerminal => {
            let mut contract = read(&fixture, archive);
            if variant == SeparateBase {
                contract["baseRevision"] = json!("4".repeat(40));
            } else {
                contract["scope"] = fixture.write_report["changedPaths"].clone();
            }
            let bytes = document(&contract);
            let contract_digest = Digest::sha256_bytes(bytes.as_bytes());
            fixture.files.insert(PathBuf::from(archive), bytes);
            let manifest_path = format!(".ai/work-items/archive/{WORK_ITEM}.archive.json");
            let mut manifest = read(&fixture, &manifest_path);
            manifest["files"]["contractDigest"] = json!(contract_digest);
            put(&mut fixture, &manifest_path, &manifest);
            for (path, _) in &transitions {
                fixture.files.remove(Path::new(path)).unwrap();
            }
            for receipt in [&mut root, &mut merge, &mut cleanup] {
                receipt["contractDigest"] = json!(contract_digest);
                if variant == SeparateBase {
                    receipt["contractBaseRevision"] = contract["baseRevision"].clone();
                }
            }
            put(&mut fixture, &root_path, &root);
            write_transition(&mut fixture, &stem, 1, &root, &merge);
            let path = write_transition(&mut fixture, &stem, 2, &merge, &cleanup);
            set_head(&mut close, &path, &cleanup, 2);
            finalization = Some(path);
            if variant == SelfTerminal {
                for (path, contents) in &mut fixture.files {
                    if path.starts_with("docs/reference") {
                        *contents = contents.replace(
                            "future lifecycle paths.",
                            &format!("archive `{archive}`; verification `{verification}`; finalization `{root_path}`; close `{close_path}`."),
                        );
                        if path.ends_with("reference-parity.ja.md") {
                            *contents =
                                contents.replace(" — fixture ja |", " — fixture |").replace(
                                    "In progress → Implemented after verified close",
                                    "In progress → verified close 後 Implemented",
                                );
                        } else if path.ends_with("reference-parity.zh-CN.md") {
                            *contents = contents.replace(" — fixture zh |", " — fixture |");
                        }
                    }
                }
            }
        }
        Superseded | ConfirmedRecovery | HistoricalRecovery | InvalidRecovery | RetriedRecovery => {
            let repository = close["repositoryId"].clone();
            let legacy_close = || {
                json!({
                    "workItemId": WORK_ITEM, "repositoryId": repository, "state": "closed",
                    "decisionState": "confirmed", "humanDecision": "synthetic descriptive close",
                })
            };
            let recovery_root = format!(".ai/decisions/{WORK_ITEM}.recovery");
            let record = |decision| {
                json!({
                    "schemaVersion": 1, "workItemId": WORK_ITEM, "predecessorWorkItemId": WORK_ITEM,
                    "decision": decision, "repositoryId": repository, "reason": "synthetic recovery",
                    "evidenceRefs": [verification],
                })
            };
            let mut terminal = record(if matches!(variant, RetriedRecovery | Superseded) {
                "supersede"
            } else {
                "successor"
            });
            terminal["successorWorkItemId"] = json!("WI-990117-synthetic-terminal-successor");
            if variant == InvalidRecovery {
                terminal["repositoryId"] = json!(Digest::sha256_bytes(
                    b"synthetic foreign recovery repository"
                ));
            }
            let recovery_path = match variant {
                RetriedRecovery | Superseded => {
                    format!("{recovery_root}.{}.json", short_digest(&terminal))
                }
                _ => format!("{recovery_root}.json"),
            };
            put(&mut fixture, &recovery_path, &terminal);
            if variant == Superseded {
                fixture.files.remove(Path::new(&root_path)).unwrap();
                for key in [
                    "resourceFinalizationHeadDigest",
                    "resourceFinalizationHeadPath",
                    "resourceFinalizationSequence",
                ] {
                    close.as_object_mut().unwrap().remove(key);
                }
                close["humanDecision"] = json!("superseded");
                close["structuredDecision"]["decision"] = json!("superseded");
                close["structuredDecision"]["evidenceRefs"] = json!([verification, recovery_path]);
                finalization = None;
                recovery = Some(recovery_path);
            } else if variant == RetriedRecovery {
                put(
                    &mut fixture,
                    &format!("{recovery_root}.json"),
                    &record("retry"),
                );
                close = legacy_close();
            } else if variant == HistoricalRecovery {
                close = legacy_close();
            }
        }
        MissingFinalization => {
            fixture.files.remove(Path::new(&root_path)).unwrap();
        }
    }
    put(&mut fixture, close_path, &close);
    for text in fixture.expected_documents.values_mut() {
        if let Some(path) = &finalization {
            *text = text.replace(original_finalization, path);
        } else {
            *text = text
                .replace(
                    &format!("terminalFinalization: {original_finalization}\n"),
                    "",
                )
                .replace(&format!("; finalization `{original_finalization}`"), "");
        }
    }
    if let Some(path) = &recovery {
        for (document, text) in &mut fixture.expected_documents {
            if document.starts_with("docs/reference") {
                *text = text.replace(
                    &format!("close `{close_path}`."),
                    &format!("close `{close_path}`; recovery `{path}`."),
                );
            }
        }
    }
    fixture.write_report["terminalEvidence"]["finalization"] = json!(finalization);
    fixture
}
