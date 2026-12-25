use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io::Read, path::Path};

pub(super) const SEAL: &str = "public-acceptance-binding.json";
const MAX_RECEIPT_BYTES: u64 = 1024 * 1024;

pub(super) struct Attempt<'a> {
    pub(super) target: &'a str,
    pub(super) from_tag: &'a str,
    pub(super) tag: &'a str,
    pub(super) workflow_head: &'a str,
    pub(super) source_revision: &'a str,
    pub(super) plan_digest: &'a str,
    pub(super) run: u64,
    pub(super) attempt: u32,
}

pub(super) struct VerifiedAttempt(Vec<u8>);

impl Attempt<'_> {
    pub(super) fn seal(&self, handoff: &Path, root: &Path) -> Result<()> {
        let binding = self.binding(handoff, root)?;
        fs::write(root.join(SEAL), binding)?;
        Ok(())
    }

    pub(super) fn verify(&self, handoff: &Path, root: &Path) -> Result<VerifiedAttempt> {
        let recorded = read_record(&root.join(SEAL))?;
        ensure!(
            recorded == self.binding(handoff, root)?,
            "scoped public acceptance binding differs from this release attempt or the supplied evidence"
        );
        Ok(VerifiedAttempt(recorded))
    }

    fn binding(&self, handoff: &Path, root: &Path) -> Result<Vec<u8>> {
        ensure!(
            matches!(self.target, "x86_64-apple-darwin" | "aarch64-apple-darwin")
                && self.run > 0
                && self.attempt > 0
                && !self.from_tag.is_empty()
                && !self.tag.is_empty()
                && self.from_tag != self.tag,
            "invalid scoped public acceptance context"
        );
        let handoff = read_record(handoff)?;
        let identity: Value = serde_json::from_slice(&handoff)?;
        ensure!(
            identity["target"] == self.target
                && identity["tag"] == self.tag
                && identity["commit"] == self.source_revision,
            "scoped publication handoff differs from this release"
        );
        let install = self.receipts(&root.join("install"), false)?;
        let upgrade = self.receipts(&root.join("upgrade"), true)?;
        Ok(serde_json::to_vec(&json!({
            "schemaVersion": 1,
            "kind": "scoped_public_acceptance_attempt",
            "run": {"id": self.run, "attempt": self.attempt},
            "workflowHead": self.workflow_head,
            "planDigest": self.plan_digest,
            "releaseSourceRevision": self.source_revision,
            "target": self.target,
            "tag": self.tag,
            "fromTag": self.from_tag,
            "handoffDigest": digest(&handoff),
            "install": install,
            "upgrade": upgrade,
        }))?)
    }

    fn receipts(&self, dir: &Path, upgrade: bool) -> Result<Value> {
        let summary = read_record(&dir.join("acceptance.json"))?;
        let phases = read_record(&dir.join("phase-receipts.json"))?;
        let report: Value = serde_json::from_slice(&summary)?;
        let phase_store: Value = serde_json::from_slice(&phases)?;
        let identity = &phase_store["identity"];
        let tags_match = if upgrade {
            report["fromTag"] == self.from_tag
                && report["toTag"] == self.tag
                && identity["previous"]["tag"] == self.from_tag
        } else {
            report["tag"] == self.tag && identity["previous"].is_null()
        };
        ensure!(
            tags_match
                && report["target"] == self.target
                && report["releasePublished"] == true
                && report["adopterAcceptance"] == "passed"
                && identity["target"] == self.target
                && identity["source"]["commit"] == self.source_revision
                && identity["candidate"]["tag"] == self.tag,
            "scoped public receipt differs from the selected target, source or predecessor"
        );
        ensure!(
            phase_store["results"].as_array().is_some_and(|results| {
                !results.is_empty() && results.iter().all(|phase| phase["attempt"] == self.attempt)
            }),
            "scoped public phase receipts must belong to the current attempt"
        );
        Ok(json!({"summaryDigest": digest(&summary), "phaseDigest": digest(&phases)}))
    }
}

pub(super) fn documentation_view(
    verified_attempt: &VerifiedAttempt,
    handoff: &Path,
    verified_close: &Path,
    repository: &str,
    source_repository_id: &str,
) -> Result<Value> {
    let attempt: Value = serde_json::from_slice(&verified_attempt.0)?;
    let handoff_bytes = read_record(handoff)?;
    let handoff: Value = serde_json::from_slice(&handoff_bytes)?;
    let close: Value = serde_json::from_slice(&read_record(verified_close)?)?;
    let handoff_digest = digest(&handoff_bytes);
    ensure!(
        Some(handoff_digest.as_str()) == attempt["handoffDigest"].as_str()
            && close["handoffSha256"].as_str() == handoff_digest.strip_prefix("sha256:")
            && close["schemaVersion"] == 1
            && close["kind"] == "selected_release_close_binding"
            && close["providerReleaseId"].as_u64().is_some_and(|id| id > 0)
            && close["providerReleaseId"] == handoff["providerReleaseId"]
            && close["tag"] == attempt["tag"]
            && close["commit"] == attempt["releaseSourceRevision"]
            && close["target"] == attempt["target"],
        "documentation evidence does not match the verified close and publication handoff"
    );
    Ok(json!({
        "schemaVersion": 1,
        "kind": "selected_release_documentation_evidence",
        "repository": repository,
        "sourceRepositoryId": source_repository_id,
        "providerReleaseId": close["providerReleaseId"],
        "tag": close["tag"],
        "target": close["target"],
        "releaseSourceRevision": attempt["releaseSourceRevision"],
        "workflowHead": attempt["workflowHead"],
        "planDigest": attempt["planDigest"],
        "run": attempt["run"],
        "fromTag": attempt["fromTag"],
        "handoffDigest": handoff_digest,
        "files": handoff["files"],
        "install": attempt["install"],
        "upgrade": attempt["upgrade"],
    }))
}

fn read_record(path: &Path) -> Result<Vec<u8>> {
    let context = || format!("read scoped public evidence {}", path.display());
    ensure!(
        fs::symlink_metadata(path).with_context(context)?.is_file(),
        "scoped public evidence must be a regular file: {}",
        path.display()
    );
    let mut bytes = Vec::new();
    fs::File::open(path)
        .with_context(context)?
        .take(MAX_RECEIPT_BYTES + 1)
        .read_to_end(&mut bytes)
        .with_context(context)?;
    ensure!(
        bytes.len() as u64 <= MAX_RECEIPT_BYTES,
        "scoped public evidence is too large"
    );
    Ok(bytes)
}

fn digest(bytes: &[u8]) -> String {
    format!("sha256:{}", hex::encode(Sha256::digest(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(target: &'static str) -> (tempfile::TempDir, Attempt<'static>) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let attempt = Attempt {
            target,
            from_tag: "v1.2.2",
            tag: "v1.2.3",
            workflow_head: "workflow-revision",
            source_revision: "source-revision",
            plan_digest: "plan-digest",
            run: 23,
            attempt: 2,
        };
        write_record(
            &root.join("handoff.json"),
            &json!({"target": target, "tag": attempt.tag, "commit": attempt.source_revision}),
        );
        for (stage, predecessor) in [("install", None), ("upgrade", Some(attempt.from_tag))] {
            let dir = root.join(stage);
            fs::create_dir(&dir).unwrap();
            write_record(
                &dir.join("acceptance.json"),
                &json!({
                    "target": target, "tag": attempt.tag, "fromTag": predecessor,
                    "toTag": attempt.tag, "releasePublished": true, "adopterAcceptance": "passed",
                }),
            );
            write_record(
                &dir.join("phase-receipts.json"),
                &json!({
                    "results": [{"attempt": attempt.attempt}],
                    "identity": {
                        "target": target, "source": {"commit": attempt.source_revision},
                        "candidate": {"tag": attempt.tag},
                        "previous": predecessor.map(|tag| json!({"tag": tag})),
                    },
                }),
            );
        }
        (directory, attempt)
    }

    fn write_record(path: &Path, value: &Value) {
        fs::write(path, serde_json::to_vec(value).unwrap()).unwrap();
    }

    #[test]
    fn documentation_view_requires_both_bound_acceptance_receipts_and_verified_close() {
        let (directory, attempt) = fixture("x86_64-apple-darwin");
        let root = directory.path();
        let handoff_path = root.join("handoff.json");
        let close_path = root.join("close.json");
        let asset_hash = "a".repeat(64);
        let mut handoff: Value = serde_json::from_slice(&fs::read(&handoff_path).unwrap()).unwrap();
        handoff["providerReleaseId"] = json!(12);
        handoff["files"] = json!({
            "release-manifest.json": {"filename": "release-manifest.json", "sha256": asset_hash, "bytes": 100}
        });
        write_record(&handoff_path, &handoff);
        attempt.seal(&handoff_path, root).unwrap();
        let legacy_close = json!({
            "schemaVersion": 1, "kind": "selected_release_close_binding",
            "providerReleaseId": 12, "tag": attempt.tag, "commit": attempt.source_revision,
            "target": attempt.target, "handoffSha256": digest(&fs::read(&handoff_path).unwrap())
                .strip_prefix("sha256:").unwrap(),
        });
        let repository_id = format!("sha256:{}", "b".repeat(64));

        let binding = attempt.verify(&handoff_path, root).unwrap();
        let view = || {
            super::documentation_view(
                &binding,
                &handoff_path,
                &close_path,
                "fixture/new-project",
                &repository_id,
            )
        };
        assert!(view().is_err());

        let mut wrong_close = legacy_close.clone();
        wrong_close["target"] = json!("aarch64-apple-darwin");
        write_record(&close_path, &wrong_close);
        assert!(view().is_err());

        write_record(&close_path, &legacy_close);
        let view = view().unwrap();
        assert_eq!(view["repository"], "fixture/new-project");
        assert_eq!(view["sourceRepositoryId"], repository_id);
        assert_eq!(view["target"], attempt.target);
        assert_eq!(view["releaseSourceRevision"], attempt.source_revision);
        assert_eq!(
            view["run"],
            json!({"id": attempt.run, "attempt": attempt.attempt})
        );
        assert_eq!(view["files"]["release-manifest.json"]["sha256"], asset_hash);
        assert_ne!(
            view["install"]["summaryDigest"],
            view["upgrade"]["summaryDigest"]
        );

        fs::remove_file(root.join("upgrade/acceptance.json")).unwrap();
        assert!(attempt.verify(&handoff_path, root).is_err());
    }

    #[test]
    fn selected_public_evidence_rejects_mismatched_target_run_or_attempt() {
        for (target, other) in [
            ("x86_64-apple-darwin", "aarch64-apple-darwin"),
            ("aarch64-apple-darwin", "x86_64-apple-darwin"),
        ] {
            let (directory, binding) = fixture(target);
            let root = directory.path();
            let handoff = root.join("handoff.json");
            binding.seal(&handoff, root).unwrap();
            binding.verify(&handoff, root).unwrap();
            for wrong in [
                Attempt {
                    target: other,
                    ..binding
                },
                Attempt {
                    run: binding.run + 1,
                    ..binding
                },
                Attempt {
                    attempt: binding.attempt + 1,
                    ..binding
                },
                Attempt {
                    plan_digest: "other-plan",
                    ..binding
                },
                Attempt {
                    from_tag: "v1.2.1",
                    ..binding
                },
            ] {
                assert!(wrong.verify(&handoff, root).is_err());
            }
        }
    }

    #[test]
    fn missing_and_unbound_public_receipts_cannot_be_sealed_or_closed() {
        let (directory, binding) = fixture("aarch64-apple-darwin");
        let root = directory.path();
        let handoff = root.join("handoff.json");
        binding.seal(&handoff, root).unwrap();
        let phases = root.join("upgrade/phase-receipts.json");
        let original = fs::read(&phases).unwrap();
        let mut value: Value = serde_json::from_slice(&original).unwrap();
        value["results"][0]["attempt"] = json!(binding.attempt - 1);
        write_record(&phases, &value);
        assert!(binding.seal(&handoff, root).is_err());
        assert!(binding.verify(&handoff, root).is_err());

        fs::write(&phases, original).unwrap();
        let summary = root.join("upgrade/acceptance.json");
        let mut value: Value = serde_json::from_slice(&fs::read(&summary).unwrap()).unwrap();
        value["fromTag"] = json!("v1.0.0");
        write_record(&summary, &value);
        assert!(binding.seal(&handoff, root).is_err());
        assert!(binding.verify(&handoff, root).is_err());
        fs::remove_file(&phases).unwrap();
        assert!(binding.seal(&handoff, root).is_err());
        assert!(binding.verify(&handoff, root).is_err());
    }
}
