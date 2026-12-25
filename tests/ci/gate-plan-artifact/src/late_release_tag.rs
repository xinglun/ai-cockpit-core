use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    env, fs,
    io::{Read, Write},
    path::Path,
    process::Command,
    thread,
    time::Duration,
};

use super::{is_full_commit, release_handoff::observed_release_commit, verify};

const TARGETS: [&str; 5] = [
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "x86_64-pc-windows-msvc",
];
const READINESS: &str = "target/release-tag-readiness.json";

fn digest(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

fn valid_digest(value: &Value) -> bool {
    value
        .as_str()
        .and_then(|v| v.strip_prefix("sha256:"))
        .is_some_and(|v| {
            cockpit_release_platform_verifier::shared_lower_hex::has_width(v, &[64])
                && v.bytes().any(|b| b != b'0')
        })
}

fn read(root: &Path, path: &str) -> Result<Vec<u8>> {
    let path = root.join(path);
    ensure!(
        path.canonicalize()? == path && fs::symlink_metadata(&path)?.is_file(),
        "Release readiness artifact must be a regular workspace file"
    );
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(8 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        !bytes.is_empty() && bytes.len() <= 8 * 1024 * 1024,
        "invalid Release readiness artifact size"
    );
    Ok(bytes)
}

fn git(root: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git").current_dir(root).args(args).output()?;
    ensure!(
        output.status.success(),
        "Release readiness Git query failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?
        .trim_end_matches(['\r', '\n'])
        .to_owned())
}

struct Run {
    repository: String,
    repository_id: String,
    tag: String,
    head: String,
    tree: String,
    branch: String,
    actor: String,
    run_id: u64,
    plan_digest: String,
}

fn role_allows_release(permission: &Value) -> bool {
    match permission["permission"].as_str() {
        Some("admin" | "maintain") => true,
        Some("write") => permission["role_name"] == "maintain",
        _ => false,
    }
}

impl Run {
    fn observe(root: &Path) -> Result<Self> {
        let tag = env::var("RELEASE_TAG")?;
        let head = env::var("GITHUB_SHA")?;
        let branch = format!("release/{tag}");
        let run_id = env::var("GITHUB_RUN_ID")?.parse::<u64>()?;
        let actor = env::var("GITHUB_ACTOR")?;
        let repository_id = env::var("GITHUB_REPOSITORY_ID")?;
        ensure!(
            !tag.is_empty()
                && tag.starts_with('v')
                && tag[1..].split('.').count() == 3
                && tag[1..]
                    .split('.')
                    .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
                && is_full_commit(&head)
                && env::var("GITHUB_REF")? == format!("refs/heads/{branch}")
                && env::var("GITHUB_WORKFLOW_SHA")? == head
                && env::var("GITHUB_EVENT_NAME")? == "workflow_dispatch"
                && env::var("GITHUB_RUN_ATTEMPT")? == "1"
                && env::var("GITHUB_TRIGGERING_ACTOR")? == actor
                && !actor.is_empty()
                && actor
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                && run_id > 0
                && repository_id.parse::<u64>()? > 0,
            "late tag requires the current fresh independent Release dispatch"
        );
        ensure!(
            git(root, &["--no-replace-objects", "rev-parse", "HEAD"])? == head,
            "late tag checkout revision mismatch"
        );
        let tree = git(root, &["--no-replace-objects", "rev-parse", "HEAD^{tree}"])?;
        ensure!(is_full_commit(&tree), "invalid late tag checkout tree");
        git(
            root,
            &["--no-replace-objects", "diff", "--quiet", "HEAD", "--"],
        )?;
        let run = Self {
            repository: env::var("GITHUB_REPOSITORY")?,
            repository_id,
            tag,
            head,
            tree,
            branch,
            actor,
            run_id,
            plan_digest: env::var("RELEASE_PLAN_DIGEST")?,
        };
        ensure!(
            valid_digest(&json!(run.plan_digest)),
            "invalid ReleasePlan digest"
        );
        run.check_branch(root)?;
        run.verify_actor_permission(root)?;
        Ok(run)
    }

    fn verify_actor_permission(&self, root: &Path) -> Result<()> {
        let query = |endpoint: &str| -> Result<Value> {
            let result = Command::new("gh")
                .current_dir(root)
                .args(["api", "--hostname", "github.com", endpoint])
                .output()?;
            ensure!(
                result.status.success(),
                "current Release actor authority could not be observed"
            );
            Ok(serde_json::from_slice(&result.stdout)?)
        };
        let endpoint = format!("repos/{}", self.repository);
        let repository = query(&endpoint)?;
        ensure!(
            repository["id"].as_u64() == Some(self.repository_id.parse()?),
            "current Release provider repository identity changed"
        );
        let permission = query(&format!(
            "{endpoint}/collaborators/{}/permission",
            self.actor
        ))?;
        ensure!(
            role_allows_release(&permission),
            "current Release actor no longer has admin or maintain authority"
        );
        Ok(())
    }

    fn check_branch(&self, root: &Path) -> Result<()> {
        let reference = format!("refs/heads/{}", self.branch);
        let remote = git(root, &["ls-remote", "origin", &reference])?;
        ensure!(
            remote == format!("{}\t{reference}", self.head),
            "release branch no longer points to the accepted candidate"
        );
        Ok(())
    }

    fn check_tag(&self, root: &Path) -> Result<bool> {
        match observed_release_commit(root, &self.tag)? {
            Some(commit) => {
                ensure!(
                    commit == self.head,
                    "immutable release tag already identifies another commit"
                );
                Ok(true)
            }
            None => Ok(false),
        }
    }
}

fn validate_join(join: &Value, identity: &Value, order: &Value) -> Result<()> {
    let gates = order
        .as_array()
        .context("missing release execution order")?;
    ensure!(
        !gates.is_empty()
            && gates.iter().all(Value::is_string)
            && gates
                .iter()
                .map(|v| v.as_str().unwrap_or_default())
                .collect::<BTreeSet<_>>()
                .len()
                == gates.len()
            && join["schemaVersion"] == 1
            && join["kind"] == "independent_release_native_join"
            && join["state"] == "passed"
            && join["complete"] == true
            && &join["identity"] == identity
            && &join["executionOrder"] == order,
        "native release join does not bind the complete current plan and route"
    );
    let targets = join["targets"]
        .as_array()
        .context("missing native release targets")?;
    let mut actual = BTreeSet::new();
    for target in targets {
        let name = target["target"].as_str().context("native target missing")?;
        let passed = target["passedGateCount"]
            .as_u64()
            .context("missing passed Gate count")?;
        let witnesses = target["hostWitnessRequiredCount"]
            .as_u64()
            .context("missing witness Gate count")?;
        let skipped = target["notApplicableCount"]
            .as_u64()
            .context("missing not-applicable Gate count")?;
        ensure!(
            actual.insert(name)
                && TARGETS.contains(&name)
                && valid_digest(&target["executorDigest"])
                && valid_digest(&target["nativeReportDigest"])
                && valid_digest(&target["workspaceCoverageDigest"])
                && target["gateCount"].as_u64() == Some(gates.len() as u64)
                && passed > 0
                && passed
                    .checked_add(witnesses)
                    .and_then(|n| n.checked_add(skipped))
                    == Some(gates.len() as u64),
            "native target acceptance is incomplete or duplicate"
        );
    }
    ensure!(
        actual == TARGETS.into_iter().collect(),
        "exactly five native release targets required"
    );
    Ok(())
}

fn readiness(root: &Path, run: &Run) -> Result<Value> {
    verify(root, "x86_64-unknown-linux-gnu")?;
    let plan_bytes = read(
        root,
        "target/release-native-publish-plan/release-input-preflight.json",
    )?;
    let plan: Value = serde_json::from_slice(&plan_bytes)?;
    let request = &plan["plan"]["request"];
    let binding = &request["sourceReleaseEvidence"]["branchBinding"];
    let route_bytes = read(
        root,
        "target/release-native-publish-plan/release-quality-route.json",
    )?;
    let route: Value = serde_json::from_slice(&route_bytes)?;
    let manifest_bytes = read(root, "dist/release-manifest.json")?;
    let manifest: Value = serde_json::from_slice(&manifest_bytes)?;
    let manifest_digest = digest(&read(root, "tests/ci/repository_gate_manifest.json")?);
    let early: Value =
        serde_json::from_slice(&read(root, "provider-state/provider-release-state.json")?)?;
    ensure!(
        plan["planDigest"] == run.plan_digest
            && request["mode"] == "source_only_release"
            && request["repositoryId"] == run.repository_id
            && request["tag"] == run.tag
            && request["headRevision"] == run.head
            && request["sourceRevision"] == run.head
            && request.get("publishTarget").is_none()
            && request.get("workItemId").is_none()
            && request.get("contractPath").is_none()
            && request.get("sourceContractPath").is_none()
            && binding["candidateRevision"] == run.head
            && binding["candidateTree"] == run.tree
            && binding["workflowRevision"] == run.head
            && binding["branch"] == run.branch
            && binding["runId"] == run.run_id
            && binding["runAttempt"] == 1
            && binding["actor"] == run.actor
            && binding["manifestDigest"] == manifest_digest
            && route["headRevision"] == run.head
            && route["baseRevision"] == request["baseRevision"]
            && route["manifestDigest"] == manifest_digest
            && valid_digest(&route["receiptDigest"])
            && manifest["commit"] == run.head
            && manifest["tag"] == run.tag
            && manifest["version"]
                .as_str()
                .is_some_and(|version| run.tag == format!("v{version}"))
            && early["schemaVersion"] == 1
            && early["state"] == "new"
            && early["tag"] == run.tag
            && early["commit"] == run.head,
        "late tag source, manifest, plan, route or provider receipt is inconsistent"
    );
    let identity = json!({
        "repositoryId": run.repository_id, "releasePlanDigest": run.plan_digest,
        "routeDigest": route["receiptDigest"], "sourceRevision": run.head, "sourceTree": run.tree,
        "manifestDigest": manifest_digest, "runId": run.run_id, "runAttempt": 1,
    });
    let join_bytes = read(
        root,
        "target/release-native-publish-evidence/release-native-join.json",
    )?;
    validate_join(
        &serde_json::from_slice(&join_bytes)?,
        &identity,
        &route["executionOrder"],
    )?;
    let validated = Command::new(root.join("tools/cockpit-release"))
        .current_dir(root)
        .args([
            "validate",
            "--manifest",
            "dist/release-manifest.json",
            "--dist",
            "dist",
        ])
        .status()?;
    ensure!(
        validated.success(),
        "late tag distribution validation failed: {validated}"
    );
    run.check_tag(root)?;
    Ok(json!({
        "schemaVersion":1, "kind":"independent_release_tag_readiness", "state":"ready",
        "repository": run.repository, "identity":identity, "tag":run.tag,
        "branch":run.branch, "actor":run.actor,
        "releaseManifestDigest":digest(&manifest_bytes),
        "planArtifactDigest":digest(&plan_bytes), "routeArtifactDigest":digest(&route_bytes),
        "nativeJoinDigest":digest(&join_bytes),
    }))
}

pub(super) fn prepare(root: &Path) -> Result<()> {
    let root = root.canonicalize()?;
    let run = Run::observe(&root)?;
    let receipt = readiness(&root, &run)?;
    let path = root.join(READINESS);
    let file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)?;
    serde_json::to_writer_pretty(&file, &receipt)?;
    (&file).write_all(b"\n")?;
    file.sync_all()?;
    Ok(())
}

fn create_ref(root: &Path, run: &Run) -> Result<()> {
    run.verify_actor_permission(root)?;
    let endpoint = format!("repos/{}/git/tags", run.repository);
    let tag_object = Command::new("gh")
        .current_dir(root)
        .args([
            "api",
            "--hostname",
            "github.com",
            "--method",
            "POST",
            &endpoint,
            "-f",
            &format!("tag={}", run.tag),
            "-f",
            &format!("message=Release {}", run.tag),
            "-f",
            &format!("object={}", run.head),
            "-f",
            "type=commit",
        ])
        .output()?;
    if !tag_object.status.success() {
        eprintln!(
            "annotated tag creation was not confirmed: {}",
            String::from_utf8_lossy(&tag_object.stderr)
        );
        return Ok(());
    }
    let observation: Value = serde_json::from_slice(&tag_object.stdout)?;
    let object = observation["sha"]
        .as_str()
        .context("provider returned no tag object")?;
    ensure!(
        is_full_commit(object)
            && observation["tag"] == run.tag
            && observation["object"]["sha"] == run.head
            && observation["object"]["type"] == "commit",
        "provider created an unexpected tag object"
    );
    run.check_branch(root)?;
    if run.check_tag(root)? {
        return Ok(());
    }
    run.verify_actor_permission(root)?;
    let endpoint = format!("repos/{}/git/refs", run.repository);
    let reference = Command::new("gh")
        .current_dir(root)
        .args([
            "api",
            "--hostname",
            "github.com",
            "--method",
            "POST",
            &endpoint,
            "-f",
            &format!("ref=refs/tags/{}", run.tag),
            "-f",
            &format!("sha={object}"),
        ])
        .output()?;
    if !reference.status.success() {
        eprintln!(
            "immutable tag ref creation not confirmed: {}",
            String::from_utf8_lossy(&reference.stderr)
        );
    }
    Ok(())
}

pub(super) fn create(root: &Path) -> Result<()> {
    let root = root.canonicalize()?;
    let run = Run::observe(&root)?;
    let prior: Value = serde_json::from_slice(&read(&root, READINESS)?)?;
    ensure!(
        prior == readiness(&root, &run)?,
        "independent tag readiness changed before creation"
    );
    if !run.check_tag(&root)? {
        create_ref(&root, &run)?;
    }
    for _ in 0..120 {
        run.check_branch(&root)?;
        if run.check_tag(&root)? {
            return Ok(());
        }
        thread::sleep(Duration::from_secs(5));
    }
    anyhow::bail!("immutable annotated tag was not confirmed; publication remains blocked")
}

pub(super) fn confirm(root: &Path) -> Result<()> {
    let root = root.canonicalize()?;
    let run = Run::observe(&root)?;
    let prior: Value = serde_json::from_slice(&read(&root, READINESS)?)?;
    ensure!(
        prior["schemaVersion"] == 1
            && prior["kind"] == "independent_release_tag_readiness"
            && prior["state"] == "ready"
            && prior["repository"] == run.repository
            && prior["tag"] == run.tag
            && prior["branch"] == run.branch
            && prior["actor"] == run.actor
            && prior["identity"]["repositoryId"] == run.repository_id
            && prior["identity"]["sourceRevision"] == run.head
            && prior["identity"]["sourceTree"] == run.tree
            && prior["identity"]["releasePlanDigest"] == run.plan_digest
            && prior["identity"]["runId"] == run.run_id
            && prior["identity"]["runAttempt"] == 1,
        "final Release tag readiness no longer identifies the current candidate"
    );
    for (field, path) in [
        ("releaseManifestDigest", "dist/release-manifest.json"),
        (
            "planArtifactDigest",
            "target/release-native-publish-plan/release-input-preflight.json",
        ),
        (
            "routeArtifactDigest",
            "target/release-native-publish-plan/release-quality-route.json",
        ),
        (
            "nativeJoinDigest",
            "target/release-native-publish-evidence/release-native-join.json",
        ),
    ] {
        ensure!(
            prior[field] == digest(&read(&root, path)?),
            "final Release readiness artifact changed: {field}"
        );
    }
    ensure!(run.check_tag(&root)?, "final Release tag does not exist");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_readiness_rejects_incomplete_wrong_or_duplicate_native_evidence() {
        for accepted in [
            json!({"permission":"admin"}),
            json!({"permission":"maintain"}),
            json!({"permission":"write","role_name":"maintain"}),
        ] {
            assert!(role_allows_release(&accepted));
        }
        for revoked in [
            json!({"permission":"write","role_name":"write"}),
            json!({"permission":"write"}),
            json!({"permission":"triage"}),
            json!({"permission":"read"}),
            json!({"permission":"none","role_name":"maintain"}),
            json!({}),
        ] {
            assert!(!role_allows_release(&revoked));
        }
        let identity = json!({"runId":10,"runAttempt":1});
        let order = json!(["gate"]);
        let hash = digest(b"fixture");
        let target = |name| {
            json!({"target":name,"executorDigest":hash,"nativeReportDigest":hash,
            "workspaceCoverageDigest":hash,"gateCount":1,"passedGateCount":1,"hostWitnessRequiredCount":0,"notApplicableCount":0})
        };
        let valid = json!({"schemaVersion":1,"kind":"independent_release_native_join","state":"passed",
            "complete":true,"identity":identity,"executionOrder":order,"targets":TARGETS.map(target)});
        validate_join(&valid, &identity, &order).unwrap();
        for (key, value) in [
            ("complete", json!(false)),
            ("state", json!("failed")),
            ("identity", json!({"runId":11})),
            ("executionOrder", json!(["other"])),
        ] {
            let mut bad = valid.clone();
            bad[key] = value;
            assert!(validate_join(&bad, &identity, &order).is_err());
        }
        let mut bad = valid.clone();
        bad["targets"].as_array_mut().unwrap().pop();
        assert!(validate_join(&bad, &identity, &order).is_err());
        let mut bad = valid.clone();
        bad["targets"][0] = bad["targets"][1].clone();
        assert!(validate_join(&bad, &identity, &order).is_err());
        let mut bad = valid.clone();
        bad["targets"][0]["passedGateCount"] = json!(0);
        assert!(validate_join(&bad, &identity, &order).is_err());
        let mut bad = valid;
        bad["targets"][0]["workspaceCoverageDigest"] = json!(format!("sha256:{}", "0".repeat(64)));
        assert!(validate_join(&bad, &identity, &order).is_err());
    }
}
