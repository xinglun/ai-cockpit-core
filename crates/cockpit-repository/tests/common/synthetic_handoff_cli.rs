use super::synthetic_promotion_documents::{PromotionDocumentFixture, WORK_ITEM, fixture};
use super::{
    assert_promotion_rejected, assert_promotion_report, missing_regular_file, promotion_files,
    run_native_document_check, run_native_document_promotion, write_synthetic_inputs,
};
use cockpit_core::Digest;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

const CONTEXT_FIELDS: [&str; 6] = [
    "baseBranch",
    "baseRemote",
    "branch",
    "provider",
    "pullRequest",
    "worktree",
];
const RESOURCE_MISMATCH: &str = "finalization concrete resource identity mismatch";
const CONTEXT_MISMATCH: &str = "finalization resource context identity mismatch";
const CONTEXT_FIELDS_REQUIRED: &str =
    "resource context binding must contain six complete identity fields";
const BINDING_MISMATCH: &str = "resource context binding identity or archive digest mismatch";
const INVALID_RUNTIME: &str = "resource context binding Runtime metadata is invalid";
const CLOSE_MISMATCH: &str = "close finalization head binding mismatch";
const RETAINED_REJECTED: &str = "direct terminal finalization must be deleted or abandoned, or retained with a close that cites the exact head by digest";

#[derive(Clone, Copy, Debug)]
enum ContractContext {
    Null,
    Absent,
    Matching,
    Conflicting,
}

#[derive(Clone, Copy)]
enum End {
    Direct,
    Chained,
    Retained(&'static str),
}

#[derive(Clone, Copy)]
enum Change {
    Set(&'static str, &'static str),
    Remove(&'static str),
}

impl Change {
    fn apply(self, value: &mut Value) {
        match self {
            Self::Set(path, input) => {
                *value.pointer_mut(path).unwrap() = serde_json::from_str(input).unwrap()
            }
            Self::Remove(field) => {
                value.as_object_mut().unwrap().remove(field).unwrap();
            }
        }
    }
}

struct Handoff {
    seed: PromotionDocumentFixture,
    archive: String,
    manifest: String,
    verification: String,
    root: String,
    close: String,
    binding: String,
    original_head: String,
    branches: Vec<(String, Value)>,
    receipt: Value,
    decision: Value,
    context_binding: Value,
}

fn canonical(value: &Value) -> String {
    cockpit_protocol::digest_json(value).unwrap().to_string()
}

fn text(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap() + "\n"
}

impl Handoff {
    fn new(contract_context: ContractContext, end: End) -> Self {
        let mut seed = fixture();
        let refs = seed.write_report["terminalEvidence"].clone();
        let path = |key: &str| refs[key].as_str().unwrap().to_owned();
        let archive = path("archive");
        let verification = path("verification");
        let close = path("close");
        let original_head = path("finalization");
        let stem = format!(".ai/decisions/{WORK_ITEM}.finalize");
        let root = format!("{stem}.json");
        let manifest = format!(".ai/work-items/archive/{WORK_ITEM}.archive.json");
        let binding = format!(".ai/decisions/{WORK_ITEM}.resource-context.json");
        let read =
            |path: &str| -> Value { serde_json::from_str(&seed.files[Path::new(path)]).unwrap() };
        let mut contract = read(&archive);
        let context = contract["resourceContext"].clone();
        let mut archive_manifest = read(&manifest);
        let mut receipt = read(&root);
        let decision = read(&close);
        let mut transitions = seed
            .files
            .iter()
            .filter_map(|(path, contents)| {
                path.to_str()
                    .filter(|p| p.starts_with(&format!("{stem}.")) && *p != root)?;
                Some((
                    path.to_str().unwrap().to_owned(),
                    serde_json::from_str::<Value>(contents).unwrap(),
                ))
            })
            .collect::<Vec<_>>();
        transitions.sort_by_key(|(_, v)| v["sequence"].as_u64().unwrap());
        match contract_context {
            ContractContext::Null => contract["resourceContext"] = Value::Null,
            ContractContext::Absent => {
                contract.as_object_mut().unwrap().remove("resourceContext");
            }
            ContractContext::Matching => {}
            ContractContext::Conflicting => {
                contract["resourceContext"]["branch"] = json!("fixture/foreign")
            }
        }
        let contract_text = text(&contract);
        let contract_digest = Digest::sha256_bytes(contract_text.as_bytes());
        archive_manifest["files"]["contractDigest"] = json!(contract_digest);
        let manifest_text = text(&archive_manifest);
        let context_binding = json!({
            "schemaVersion": 1, "operation": "resource_context_binding",
            "repositoryId": receipt["repositoryId"], "workItemId": WORK_ITEM,
            "contractDigest": contract_digest, "archiveManifestDigest": Digest::sha256_bytes(manifest_text.as_bytes()),
            "resourceContext": context, "runtimeVersion": receipt["runtimeVersion"], "runtimeDigest": receipt["runtimeDigest"],
            "recordedAt": "2000-02-05T00:00:00Z",
        });
        let bind_concrete_resources = |value: &mut Value| {
            value["contractDigest"] = json!(contract_digest);
            value["branch"] = json!({
                "name": context["branch"], "remote": context["baseRemote"],
                "headRevision": value["pullRequest"]["headRevision"],
            });
            value["worktree"] = json!({
                "branch": context["branch"], "path": context["worktree"],
                "headRevision": value["pullRequest"]["headRevision"], "worktreeId": "synthetic-handoff-worktree",
            });
        };
        for (path, step) in &mut transitions {
            seed.files.remove(Path::new(path)).unwrap();
            bind_concrete_resources(&mut step["receipt"]);
        }
        match end {
            End::Direct | End::Retained(_) => {
                receipt = transitions.pop().unwrap().1["receipt"].clone();
                transitions.clear();
                if let End::Retained(worktree) = end {
                    receipt["result"]["disposition"] = json!("retained");
                    receipt["before"]["worktree"] = json!(worktree);
                    receipt["after"] = receipt["before"].clone();
                }
            }
            End::Chained => bind_concrete_resources(&mut receipt),
        }
        seed.files.insert(PathBuf::from(&archive), contract_text);
        seed.files.insert(PathBuf::from(&manifest), manifest_text);
        let mut result = Self {
            seed,
            archive,
            manifest,
            verification,
            root,
            close,
            binding,
            original_head,
            branches: transitions,
            receipt,
            decision,
            context_binding,
        };
        result.bind_result();
        result
    }

    fn bind_result(&mut self) {
        let mut predecessor = canonical(&self.receipt);
        let mut head = self.root.clone();
        for (previous_path, step) in &mut self.branches {
            self.seed.files.remove(Path::new(previous_path));
            step["predecessorReceiptDigest"] = json!(predecessor);
            let step_digest = canonical(step);
            let path = format!(
                "{}.{}.json",
                self.root.strip_suffix(".json").unwrap(),
                step_digest.strip_prefix("sha256:").unwrap()
            );
            self.seed.files.insert(PathBuf::from(&path), text(step));
            *previous_path = path.clone();
            head = path;
            predecessor = canonical(&step["receipt"]);
        }
        let previously_projected = self.seed.write_report["terminalEvidence"]["finalization"]
            .as_str()
            .unwrap();
        for doc in self.seed.expected_documents.values_mut() {
            *doc = doc.replace(previously_projected, &head);
        }
        self.seed.write_report["terminalEvidence"]["finalization"] = json!(head);
        self.decision["resourceFinalizationHeadPath"] = json!(head);
        self.decision["resourceFinalizationHeadDigest"] = json!(predecessor);
        self.decision["resourceFinalizationSequence"] = json!(self.branches.len());
        let citation = if self.receipt["result"]["disposition"] == "retained" {
            format!("{head}@{predecessor}")
        } else {
            head
        };
        self.decision["structuredDecision"]["evidenceRefs"] = json!([self.verification, citation]);
    }

    fn persist(&mut self) {
        for (path, value) in [
            (&self.root, &self.receipt),
            (&self.close, &self.decision),
            (&self.binding, &self.context_binding),
        ] {
            self.seed.files.insert(PathBuf::from(path), text(value));
        }
    }

    fn accepted(mut self, name: &str, reapply: bool) -> usize {
        self.persist();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        write_synthetic_inputs(root, &self.seed.files);
        let mut expected = promotion_files(root).regular;
        expected.extend(
            self.seed
                .expected_documents
                .into_iter()
                .map(|(path, content)| (path, content.into_bytes())),
        );
        let output = run_native_document_promotion(root, WORK_ITEM);
        let mut report = self.seed.write_report;
        assert_promotion_report(&output, &report, name);
        let actual = promotion_files(root);
        assert_eq!(actual.regular, expected, "{name}");
        assert!(actual.links.is_empty(), "{name}");

        report["state"] = json!("current");
        report["mode"] = json!("check");
        report["changedPaths"] = json!([]);
        let output = run_native_document_check(root, WORK_ITEM);
        assert_promotion_report(&output, &report, name);
        let actual = promotion_files(root);
        assert_eq!(actual.regular, expected, "{name}");
        assert!(actual.links.is_empty(), "{name}");

        if reapply {
            report["mode"] = json!("write");
            let output = run_native_document_promotion(root, WORK_ITEM);
            assert_promotion_report(&output, &report, name);
            let actual = promotion_files(root);
            assert_eq!(actual.regular, expected, "{name}");
            assert!(actual.links.is_empty(), "{name}");
            3
        } else {
            2
        }
    }

    fn rejected(mut self, name: impl std::fmt::Debug, reason: &str) {
        self.persist();
        self.reject_files(name, |_, _| {}, |_, _| reason.to_owned());
    }

    fn reject_files(
        self,
        name: impl std::fmt::Debug,
        change: impl FnOnce(&Path, &Self),
        diagnostic: impl FnOnce(&Path, &Self) -> String,
    ) {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        write_synthetic_inputs(root, &self.seed.files);
        change(root, &self);
        let before = promotion_files(root);
        let output = run_native_document_promotion(root, WORK_ITEM);
        let reason = diagnostic(root, &self);
        if reason.ends_with(": malformed JSON:") {
            assert_eq!(output.status.code(), Some(1), "{name:?}: {output:?}");
            assert!(output.stdout.is_empty(), "{name:?}: {output:?}");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                stderr.starts_with(&format!("closed Work Item promotion failed: {reason}")),
                "{name:?}: {stderr}"
            );
        } else {
            assert_promotion_rejected(&output, &reason, &name);
        }
        let actual = promotion_files(root);
        assert_eq!(actual.regular, before.regular, "{name:?}");
        assert_eq!(actual.links, before.links, "{name:?}");
    }
}

fn direct() -> Handoff {
    Handoff::new(ContractContext::Null, End::Direct)
}

#[test]
fn synthetic_handoff_accepts_bound_root_chain_and_retained_close() {
    let mut count = direct().accepted("sequence zero", true);
    for context in [
        ContractContext::Null,
        ContractContext::Absent,
        ContractContext::Matching,
    ] {
        count += Handoff::new(context, End::Chained)
            .accepted(&format!("sequence two {context:?}"), true);
    }
    for (case, state) in [
        ("retained approved", "clean"),
        ("retained clean", "clean"),
        ("retained dirty", "dirty"),
    ] {
        count += Handoff::new(ContractContext::Null, End::Retained(state)).accepted(case, false);
    }
    assert_eq!(count, 18);
}

#[test]
fn synthetic_handoff_rejects_changed_identity_and_close_bindings() {
    use Change::{Remove, Set};
    let foreign = "\"synthetic-foreign\"";
    for change in [
        Remove("branch"),
        Remove("worktree"),
        Set("/branch/name", foreign),
        Set("/branch/remote", foreign),
        Set("/worktree/branch", foreign),
        Set("/worktree/path", "\"/tmp/synthetic-foreign\""),
        Set("/worktree/worktreeId", "\"\""),
        Set("/worktree/worktreeId", "false"),
    ] {
        let mut handoff = direct();
        change.apply(&mut handoff.receipt);
        handoff.bind_result();
        handoff.rejected("concrete receipt resource", RESOURCE_MISMATCH);
    }
    let mut changed_chain = Handoff::new(ContractContext::Null, End::Chained);
    for (_, step) in &mut changed_chain.branches {
        step["receipt"]["worktree"]["worktreeId"] = json!("synthetic-foreign-worktree");
    }
    changed_chain.bind_result();
    changed_chain.rejected("changed chain worktree", RESOURCE_MISMATCH);

    for (change, reason) in [
        (Set("/resourceFinalizationSequence", "1"), CLOSE_MISMATCH),
        (
            Set("/resourceFinalizationSequence", "false"),
            "close finalization sequence is invalid",
        ),
        (
            Set(
                "/resourceFinalizationHeadPath",
                "\".ai/decisions/foreign.finalize.json\"",
            ),
            CLOSE_MISMATCH,
        ),
        (
            Set("/resourceFinalizationHeadDigest", "\"sha256:bad\""),
            CLOSE_MISMATCH,
        ),
    ] {
        let mut handoff = direct();
        change.apply(&mut handoff.decision);
        handoff.rejected("concrete close head", reason);
    }
    for change in [
        Set("/provider", foreign),
        Set(
            "/pullRequest/url",
            "\"https://example.invalid/pull/990120\"",
        ),
    ] {
        let mut handoff = direct();
        change.apply(&mut handoff.receipt);
        handoff.bind_result();
        handoff.rejected("receipt context", CONTEXT_MISMATCH);
    }
    Handoff::new(ContractContext::Conflicting, End::Direct).rejected(
        "conflicting Contract",
        "resource context binding conflicts with archived Contract",
    );
}

#[test]
fn synthetic_handoff_rejects_incomplete_foreign_or_provisional_binding() {
    for field in CONTEXT_FIELDS {
        let mut handoff = direct();
        handoff.context_binding["resourceContext"][field] = json!("");
        handoff.rejected(("empty", field), CONTEXT_FIELDS_REQUIRED);
        let mut handoff = direct();
        handoff.context_binding["resourceContext"][field] = json!("synthetic-foreign");
        handoff.rejected(("foreign", field), CONTEXT_MISMATCH);
    }
    for field in ["baseBranch", "baseRemote", "provider", "pullRequest"] {
        let mut handoff = direct();
        handoff.context_binding["resourceContext"][field] = json!("pending:synthetic");
        handoff.rejected(
            ("provisional", field),
            "resource context binding must not be provisional",
        );
    }
    let mut handoff = direct();
    handoff.context_binding["resourceContext"]["extra"] = json!(true);
    handoff.rejected("extra resource field", CONTEXT_FIELDS_REQUIRED);
    let mut handoff = direct();
    Change::Remove("worktree").apply(&mut handoff.context_binding["resourceContext"]);
    handoff.rejected("missing resource field", CONTEXT_FIELDS_REQUIRED);

    let mismatch = json!(Digest::sha256_bytes(b"synthetic unbound evidence"));
    for (field, value, reason) in [
        ("schemaVersion", json!(2), BINDING_MISMATCH),
        ("schemaVersion", json!(true), BINDING_MISMATCH),
        ("operation", json!("synthetic-operation"), BINDING_MISMATCH),
        ("repositoryId", mismatch.clone(), BINDING_MISMATCH),
        (
            "workItemId",
            json!("WI-990111-synthetic-other"),
            BINDING_MISMATCH,
        ),
        ("contractDigest", mismatch.clone(), BINDING_MISMATCH),
        ("archiveManifestDigest", mismatch, BINDING_MISMATCH),
        ("runtimeDigest", json!("invalid"), INVALID_RUNTIME),
        ("runtimeVersion", json!(""), INVALID_RUNTIME),
        ("recordedAt", json!(""), INVALID_RUNTIME),
        (
            "unexpected",
            json!(true),
            "resource context binding fields are invalid",
        ),
    ] {
        let mut handoff = direct();
        handoff.context_binding[field] = value;
        handoff.rejected(field, reason);
    }
}

#[test]
fn synthetic_handoff_rejects_retained_close_without_exact_evidence() {
    for case in [
        "bare path",
        "wrong head",
        "deleted branch",
        "failure code",
        "missing merge commit",
        "removed worktree",
        "stale path",
        "stale digest",
        "superseded decision",
        "unmerged pull request",
        "no citation",
    ] {
        let mut handoff = Handoff::new(ContractContext::Null, End::Retained("clean"));
        match case {
            "deleted branch" => handoff.receipt["after"]["branch"] = json!("deleted"),
            "failure code" => {
                handoff.receipt["result"]["failureCodes"] = json!(["unmerged_pull_request"])
            }
            "missing merge commit" => {
                Change::Remove("mergeCommit").apply(&mut handoff.receipt["pullRequest"])
            }
            "removed worktree" => {
                handoff.receipt["before"]["worktree"] = json!("removed");
                handoff.receipt["after"]["worktree"] = json!("removed");
            }
            "unmerged pull request" => {
                handoff.receipt["before"]["pullRequest"] = json!("unmerged");
                handoff.receipt["after"]["pullRequest"] = json!("unmerged");
            }
            _ => {}
        }
        handoff.bind_result();
        let reason = match case {
            "bare path" => {
                handoff.decision["structuredDecision"]["evidenceRefs"][1] = json!(handoff.root);
                RETAINED_REJECTED
            }
            "wrong head" => {
                handoff.decision["resourceFinalizationHeadDigest"] =
                    json!(Digest::sha256_bytes(b"synthetic wrong head"));
                CLOSE_MISMATCH
            }
            "stale path" => {
                handoff.decision["structuredDecision"]["evidenceRefs"][1] =
                    json!(handoff.original_head);
                RETAINED_REJECTED
            }
            "stale digest" => {
                handoff.decision["structuredDecision"]["evidenceRefs"][1] = json!(format!(
                    "{}@{}",
                    handoff.root,
                    Digest::sha256_bytes(b"synthetic stale head")
                ));
                RETAINED_REJECTED
            }
            "superseded decision" => {
                handoff.decision["structuredDecision"]["decision"] = json!("superseded");
                "superseded close decision is inconsistent"
            }
            "no citation" => {
                handoff.decision["structuredDecision"]["evidenceRefs"] =
                    json!([handoff.verification]);
                RETAINED_REJECTED
            }
            _ => RETAINED_REJECTED,
        };
        handoff.rejected(case, reason);
    }
}

#[test]
fn synthetic_handoff_rejects_missing_malformed_and_unbound_files() {
    for (contains, reason) in [
        ("contract", "archive Contract digest mismatch"),
        ("manifest", BINDING_MISMATCH),
        (
            "missing binding",
            "no-resource legacy close contains modern finalization head fields",
        ),
        (
            "duplicate key",
            "malformed JSON: duplicate key 'schemaVersion'",
        ),
    ] {
        let mut handoff = direct();
        handoff.persist();
        handoff.reject_files(
            contains,
            |dir, h| match contains {
                "contract" | "manifest" => {
                    let path = if contains == "contract" {
                        &h.archive
                    } else {
                        &h.manifest
                    };
                    fs::write(dir.join(path), h.seed.files[Path::new(path)].clone() + " ").unwrap();
                }
                "missing binding" => fs::remove_file(dir.join(&h.binding)).unwrap(),
                "duplicate key" => {
                    let valid = &h.seed.files[Path::new(&h.binding)];
                    fs::write(
                        dir.join(&h.binding),
                        valid.replacen('{', "{\"schemaVersion\":1,", 1),
                    )
                    .unwrap();
                }
                _ => unreachable!(),
            },
            |_, _| reason.to_owned(),
        );
    }
    let mut handoff = direct();
    handoff.persist();
    handoff.reject_files(
        "malformed binding",
        |root, h| fs::write(root.join(&h.binding), "{'").unwrap(),
        |root, h| format!("{}: malformed JSON:", root.join(&h.binding).display()),
    );
    let mut handoff = direct();
    handoff.persist();
    handoff.reject_files(
        "missing root finalization",
        |root, h| fs::remove_file(root.join(&h.root)).unwrap(),
        |root, h| missing_regular_file(root, &h.root),
    );
    let mut handoff = direct();
    for field in [
        "resourceFinalizationHeadPath",
        "resourceFinalizationHeadDigest",
        "resourceFinalizationSequence",
    ] {
        Change::Remove(field).apply(&mut handoff.decision);
    }
    handoff.persist();
    handoff.reject_files(
        "spurious legacy finalization",
        |root, h| fs::remove_file(root.join(&h.binding)).unwrap(),
        |_, _| "no-resource legacy root must preserve its blocked unmerged observation".to_owned(),
    );
}

#[cfg(unix)]
#[test]
fn synthetic_handoff_rejects_symlinked_binding_and_parent() {
    let mut handoff = direct();
    handoff.persist();
    handoff.reject_files(
        "binding file link",
        |root, h| {
            let path = root.join(&h.binding);
            fs::rename(&path, path.with_file_name("synthetic-binding.original")).unwrap();
            std::os::unix::fs::symlink("synthetic-binding.original", path).unwrap();
        },
        |root, h| missing_regular_file(root, &h.binding),
    );

    let mut handoff = direct();
    handoff.persist();
    handoff.reject_files(
        "binding parent link",
        |root, _| {
            fs::rename(
                root.join(".ai/decisions"),
                root.join(".ai/synthetic-decisions"),
            )
            .unwrap();
            std::os::unix::fs::symlink("synthetic-decisions", root.join(".ai/decisions")).unwrap();
        },
        |_, _| "resource context binding parent must not be a symlink".to_owned(),
    );
}
