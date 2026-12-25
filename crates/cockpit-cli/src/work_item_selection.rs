mod recovery;
mod release;

use clap::Parser;
use cockpit_core::Digest;
use serde_json::{Value, json};
use std::{
    env,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) const COMMAND: &str = "__resolve-work-item";

#[derive(Parser)]
#[command(name = COMMAND)]
struct Options {
    #[arg(long)]
    repo: PathBuf,
    #[arg(long)]
    event: String,
    #[arg(long)]
    head: String,
    #[arg(long)]
    output: PathBuf,
    #[arg(long, default_value = "")]
    pr_head_ref: String,
    #[arg(long, default_value = "")]
    pr_url: String,
    #[arg(long, default_value = "")]
    work_item_id: String,
    #[arg(long, default_value = "")]
    contract_path: String,
    #[arg(long, default_value = "")]
    source_work_item_id: String,
    #[arg(long, default_value = "")]
    source_contract_path: String,
    #[arg(long, default_value = "")]
    from_tag: String,
    #[arg(long, default_value = "")]
    to_tag: String,
    #[arg(long, default_value = "false")]
    publish_existing_tag: String,
    #[arg(long, default_value = "false")]
    publish_candidate: String,
    #[arg(long, default_value = "false")]
    post_release_acceptance: String,
    #[arg(long, default_value = "false")]
    close_only: String,
    #[arg(long, default_value = "")]
    reuse_run_id: String,
    #[arg(long, default_value = "")]
    reuse_acceptance_run_id: String,
    #[arg(long, default_value = "")]
    handoff_run_id: String,
    #[arg(long, default_value = "")]
    github_repository: String,
    #[arg(long, default_value = "")]
    release_source_revision: String,
}

#[path = "work_item_selection/conflict_handoff.rs"]
pub(crate) mod conflict_handoff;

struct Failure {
    code: String,
    message: String,
    conflicting_active_items: Vec<String>,
}

impl Failure {
    fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            conflicting_active_items: Vec::new(),
        }
    }
}

type SelectionResult<T> = Result<T, Failure>;

struct Context<'a> {
    options: &'a Options,
    root: PathBuf,
    active: PathBuf,
    archive: PathBuf,
}

struct Contract {
    path: PathBuf,
    id: String,
    base: String,
    digest: String,
    value: Value,
}

fn regular(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
}

fn json_value(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn is_hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn is_work_item(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("WI-") else {
        return false;
    };
    let mut bytes = rest.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn is_semver_tag(value: &str) -> bool {
    let Some(version) = value.strip_prefix('v') else {
        return false;
    };
    let mut components = version.split('.');
    (0..3).all(|_| {
        components
            .next()
            .is_some_and(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    }) && components.next().is_none()
}

fn contract_id(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(".contract.json"))
        .unwrap_or_default()
}

fn canonical_digest(value: &Value) -> String {
    let bytes = serde_json::to_vec(value).expect("JSON Value is serializable");
    Digest::sha256_bytes(&bytes).to_string()
}

fn names(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|path| path.file_name().unwrap_or_default().to_string_lossy())
        .collect::<Vec<_>>()
        .join(",")
}

fn contracts(directory: &Path) -> Vec<PathBuf> {
    if !fs::symlink_metadata(directory).is_ok_and(|metadata| metadata.is_dir()) {
        return Vec::new();
    }
    let mut paths = fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".contract.json"))
        })
        .collect::<Vec<_>>();
    paths.sort_unstable();
    paths
}

fn binding(path: &Path, archived: bool) -> SelectionResult<Value> {
    let invalid = || {
        Failure::new(
            "contract_invalid",
            if archived {
                "an archived Contract is not valid JSON"
            } else {
                "an active Contract is not valid JSON"
            },
        )
    };
    let value = json_value(path).ok_or_else(invalid)?;
    if !value.is_object()
        || !(value["resourceContext"].is_null() || value["resourceContext"].is_object())
    {
        return Err(invalid());
    }
    Ok(value)
}

fn same_binding(value: &Value, branch: &str, pr: &str) -> bool {
    text(&value["resourceContext"]["branch"]) == branch
        && text(&value["resourceContext"]["pullRequest"]) == pr
}

impl Context<'_> {
    fn git_bytes(&self, arguments: &[&str]) -> Option<Vec<u8>> {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(arguments)
            .output()
            .ok()?;
        output.status.success().then_some(output.stdout)
    }

    fn git(&self, arguments: &[&str]) -> Option<String> {
        String::from_utf8(self.git_bytes(arguments)?)
            .ok()
            .map(|value| value.trim_end_matches(['\r', '\n']).to_owned())
    }

    fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    }

    fn is_release_tag_push(&self) -> bool {
        self.options.event == "push"
            && env::var("GITHUB_REF").is_ok_and(|value| value.starts_with("refs/tags/"))
    }

    fn repository_id(&self) -> SelectionResult<String> {
        json_value(&self.root.join(".ai/agent-interface.json"))
            .and_then(|value| value["repositoryId"].as_str().map(str::to_owned))
            .ok_or_else(|| {
                Failure::new(
                    "repository_identity_missing",
                    "repository interface has no repositoryId",
                )
            })
    }

    fn validate_contract(
        &self,
        path: &Path,
        requested: &str,
        kind: &str,
        archived: bool,
        repository_id: &str,
    ) -> SelectionResult<Contract> {
        let failure = |suffix, message: &str| {
            Failure::new(format!("{kind}_{suffix}"), format!("{kind} {message}"))
        };
        if !regular(path) {
            return Err(failure("not_regular", "must be a regular non-symlink file"));
        }
        let bytes = fs::read(path)
            .map_err(|_| failure("invalid", "is not valid JSON or has no workItemId"))?;
        let value: Value = serde_json::from_slice(&bytes)
            .map_err(|_| failure("invalid", "is not valid JSON or has no workItemId"))?;
        let field = |name: &str| value[name].as_str();
        let id = field("workItemId")
            .ok_or_else(|| failure("invalid", "is not valid JSON or has no workItemId"))?;
        if !requested.is_empty() && id != requested {
            return Err(if kind == "contract" {
                Failure::new(
                    "work_item_id_mismatch",
                    "selected Contract workItemId does not match the requested work_item_id",
                )
            } else {
                Failure::new(
                    "source_work_item_id_mismatch",
                    "source Contract workItemId does not match the requested source_work_item_id",
                )
            });
        }
        if field("repositoryId").ok_or_else(|| failure("invalid", "has no repositoryId"))?
            != repository_id
        {
            return Err(failure(
                "repository_mismatch",
                "belongs to a different repository",
            ));
        }
        let state = field("state").ok_or_else(|| failure("invalid", "has no state"))?;
        if !archived && matches!(state, "archived" | "closed") {
            return Err(failure("not_active", "is archived or closed"));
        }
        let base =
            field("baseRevision").ok_or_else(|| failure("invalid", "has no baseRevision"))?;
        if !is_hex(base, 40) {
            return Err(failure(
                "base_invalid",
                "baseRevision is not a full commit SHA",
            ));
        }
        if self
            .git_bytes(&["cat-file", "-e", &format!("{base}^{{commit}}")])
            .is_none()
        {
            return Err(failure(
                "base_missing",
                "baseRevision is not present in the checkout",
            ));
        }
        if value["scope"].as_array().is_none_or(Vec::is_empty) {
            return Err(failure("scope_missing", "has no non-empty scope"));
        }
        Ok(Contract {
            path: path.to_owned(),
            id: id.to_owned(),
            base: base.to_owned(),
            digest: Digest::sha256_bytes(&bytes).to_string(),
            value,
        })
    }

    fn validate_archive(
        &self,
        path: &Path,
        id: &str,
        replacement_successor: Option<&str>,
        repository_id: &str,
    ) -> SelectionResult<()> {
        let manifest_path = self.archive.join(format!("{id}.archive.json"));
        if !regular(path) {
            return Err(Failure::new(
                "archived_contract_not_regular",
                "selected archived Contract must be a regular non-symlink file",
            ));
        }
        if !regular(&manifest_path) {
            return Err(Failure::new(
                "archive_manifest_missing",
                "selected archived Contract has no regular archive manifest",
            ));
        }
        let manifest_field_error = |field| {
            Failure::new(
                "archive_manifest_invalid",
                format!("selected archive manifest has no {field}"),
            )
        };
        let manifest =
            json_value(&manifest_path).ok_or_else(|| manifest_field_error("valid workItemId"))?;
        let manifest_id = manifest["workItemId"]
            .as_str()
            .ok_or_else(|| manifest_field_error("valid workItemId"))?;
        if manifest_id != id {
            return Err(Failure::new(
                "archive_manifest_identity_mismatch",
                "archive manifest Work Item identity does not match the selected Contract",
            ));
        }
        let state = manifest["state"]
            .as_str()
            .ok_or_else(|| manifest_field_error("state"))?;
        if let Some(successor) = replacement_successor.filter(|_| state == "replaced") {
            self.validate_replaced(path, id, successor, repository_id, &manifest)?;
        } else if !matches!(state, "archived" | "superseded") {
            return Err(Failure::new(
                "archive_manifest_invalid",
                "selected archive manifest state is not archived or superseded",
            ));
        }
        let manifest_contract = manifest["files"]["contractPath"]
            .as_str()
            .ok_or_else(|| manifest_field_error("contractPath"))?;
        if manifest_contract != format!(".ai/work-items/archive/{id}.contract.json") {
            return Err(Failure::new(
                "archive_manifest_identity_mismatch",
                "archive manifest contractPath does not match the selected Contract",
            ));
        }
        let digest = manifest["files"]["contractDigest"]
            .as_str()
            .ok_or_else(|| manifest_field_error("contractDigest"))?;
        if !fs::read(path).is_ok_and(|bytes| Digest::sha256_bytes(&bytes).as_str() == digest) {
            return Err(Failure::new(
                "archive_manifest_digest_mismatch",
                "archive manifest Contract digest does not match the selected Contract",
            ));
        }
        Ok(())
    }

    fn validate_replaced(
        &self,
        path: &Path,
        id: &str,
        successor: &str,
        repository_id: &str,
        manifest: &Value,
    ) -> SelectionResult<()> {
        let fail = |message| Failure::new("recovery_binding_invalid", message);
        let receipt_path = format!(".ai/decisions/{id}.retirement.json");
        let receipt_absolute = self.root.join(&receipt_path);
        if self.root.join(".ai").is_symlink()
            || self.root.join(".ai/decisions").is_symlink()
            || !regular(&receipt_absolute)
        {
            return Err(fail(
                "replaced predecessor requires a regular retirement receipt",
            ));
        }
        if manifest["protocolVersion"] != 1
            || manifest["workItemId"] != id
            || manifest["historicalEvidence"] != true
            || manifest["closeRequired"] != false
            || manifest["retirementDisposition"] != "replaced"
            || manifest["successorWorkItemId"] != successor
            || manifest["retirementReceiptPath"] != receipt_path
        {
            return Err(fail("replaced archive does not bind the exact successor"));
        }
        let invalid_receipt = || {
            fail("retirement receipt does not bind the exact predecessor, successor and archive")
        };
        let receipt = json_value(&receipt_absolute).ok_or_else(invalid_receipt)?;
        let contract = json_value(path).ok_or_else(invalid_receipt)?;
        if receipt["schemaVersion"] != 1
            || receipt["decisionId"] != "work-item-retirement"
            || receipt["disposition"] != "replaced"
            || receipt["workItemId"] != id
            || receipt["successorWorkItemId"] != successor
            || receipt["repositoryId"] != repository_id
            || receipt["contractDigest"] != canonical_digest(&contract)
            || receipt["archiveManifestDigest"] != canonical_digest(manifest)
            || receipt["verificationClaim"] != "not_verified"
            || receipt["originalBytesPreserved"] != true
            || ["actor", "authoritySource", "reason"]
                .iter()
                .any(|key| text(&receipt[*key]).is_empty())
        {
            return Err(invalid_receipt());
        }
        for artifact in ["contract", "summary", "outcome"] {
            let relative = format!(".ai/work-items/archive/{id}.{artifact}.json");
            let absolute = self.root.join(&relative);
            if !regular(&absolute) {
                return Err(fail("retirement artifact is not regular"));
            }
            let bytes =
                fs::read(absolute).map_err(|_| fail("retirement artifact is not regular"))?;
            let digest = Digest::sha256_bytes(&bytes).to_string();
            if receipt["artifacts"][artifact]["path"] != relative
                || receipt["artifacts"][artifact]["digest"] != digest
                || manifest["files"][format!("{artifact}Path")] != relative
                || manifest["files"][format!("{artifact}Digest")] != digest
            {
                return Err(fail(
                    "retirement artifact does not match receipt and archive",
                ));
            }
        }
        Ok(())
    }

    fn ordinary(&self, mode: &str) -> Value {
        json!({
            "schemaVersion":1,"kind":"work_item_selection","state":"ready","event":self.options.event,
            "mode":mode,"headRevision":self.options.head,"releaseSourceRevision":null,"workItemId":null,
            "contractPath":null,"contractDigest":null,"baseRevision":null,
            "selectionMethod":"ordinary_repository_route","recoveryLineage":null,"fromTag":null,"toTag":null,
        })
    }

    fn select_pr(
        &self,
        active: &[PathBuf],
        archive: &[PathBuf],
    ) -> SelectionResult<(Vec<PathBuf>, &'static str)> {
        let branch = &self.options.pr_head_ref;
        let pr = &self.options.pr_url;
        let mut chosen = Vec::new();
        for path in active {
            if same_binding(&binding(path, false)?, branch, pr) {
                chosen.push(path.clone());
            }
        }
        let mut archived = Vec::new();
        for path in archive {
            if same_binding(&binding(path, true)?, branch, pr) {
                archived.push(path.clone());
            }
        }
        match (chosen.as_slice(), archived.as_slice()) {
            ([successor], [predecessor]) => {
                recovery::validate_pr_successor(self, predecessor, successor)?;
            }
            ([], [path]) => return Ok((vec![path.clone()], "archived_contract_read_only")),
            ([], [first, second]) => {
                let first_data = binding(first, true)?;
                let second_data = binding(second, true)?;
                let first_follows =
                    text(&first_data["predecessorWorkItemId"]) == contract_id(second);
                let second_follows =
                    text(&second_data["predecessorWorkItemId"]) == contract_id(first);
                let (predecessor, successor) = match (first_follows, second_follows) {
                    (true, false) => (second, first),
                    (false, true) => (first, second),
                    _ => {
                        return Err(Failure::new(
                            "work_item_contract_ambiguous",
                            "archived Contracts have no unique acyclic successor for the shared PR",
                        ));
                    }
                };
                recovery::validate_pr_successor(self, predecessor, successor)?;
                return Ok((vec![successor.clone()], "archived_contract_read_only"));
            }
            (_, []) => {}
            _ => {
                return Err(Failure::new(
                    "work_item_contract_ambiguous",
                    "shared PR has competing or undecidable active/archived Contracts",
                ));
            }
        }
        if chosen.len() > 1 && archived.is_empty() {
            let mut ids = chosen
                .iter()
                .map(|path| contract_id(path))
                .collect::<Vec<_>>();
            ids.sort_unstable();
            ids.dedup();
            if ids.len() > 1
                && ids.iter().all(|id| is_work_item(id))
                && self.repository_id().is_ok_and(|repository_id| {
                    chosen.iter().all(|path| {
                        self.validate_contract(
                            path,
                            contract_id(path),
                            "contract",
                            false,
                            &repository_id,
                        )
                        .is_ok()
                    })
                })
            {
                let mut failure = Failure::new(
                    conflict_handoff::CODE,
                    format!(
                        "multiple active Contracts are bound to this event: {}",
                        ids.join(", ")
                    ),
                );
                failure.conflicting_active_items = ids.into_iter().map(str::to_owned).collect();
                return Err(failure);
            }
        }
        if chosen.is_empty() {
            return self.select_pr_branch(active);
        }
        Ok((chosen, "pull_request_binding"))
    }

    fn select_pr_branch(
        &self,
        active: &[PathBuf],
    ) -> SelectionResult<(Vec<PathBuf>, &'static str)> {
        let branch = &self.options.pr_head_ref;
        let branch_folded = branch.to_ascii_lowercase();
        let mut chosen = Vec::new();
        let mut conflicts = Vec::new();
        for path in active {
            let value = json_value(path).ok_or_else(|| {
                Failure::new(
                    "contract_invalid",
                    "an active Contract is not valid JSON or has no workItemId",
                )
            })?;
            let id = value["workItemId"].as_str().ok_or_else(|| {
                Failure::new(
                    "contract_invalid",
                    "an active Contract is not valid JSON or has no workItemId",
                )
            })?;
            let resource = &value["resourceContext"];
            if resource.is_null() && branch_folded == format!("codex/{}", id.to_ascii_lowercase()) {
                chosen.push(path.clone());
            } else if !resource.is_null() {
                if !resource.is_object() {
                    return Err(Failure::new(
                        "contract_invalid",
                        "an active Contract resourceContext is not an object",
                    ));
                }
                if !resource["pullRequest"].is_null() && !resource["pullRequest"].is_string() {
                    return Err(Failure::new(
                        "contract_invalid",
                        "an active Contract is not valid JSON",
                    ));
                }
                if text(&resource["branch"]) == branch {
                    conflicts.push(path.clone());
                }
            }
        }
        if !chosen.is_empty() && !conflicts.is_empty() {
            return Err(Failure::new(
                "work_item_branch_conflict",
                format!(
                    "branch is already claimed by resource-bound Contract(s): {}",
                    names(&conflicts)
                ),
            ));
        }
        let method = if chosen.is_empty() {
            "pull_request_binding"
        } else {
            "pull_request_branch_work_item"
        };
        Ok((chosen, method))
    }

    fn select_push(&self, active: &[PathBuf]) -> SelectionResult<(Vec<PathBuf>, &'static str)> {
        let configured = &self.options.github_repository;
        let repository = if configured.is_empty() {
            env::var("GITHUB_REPOSITORY").unwrap_or_default()
        } else {
            configured.clone()
        };
        if repository.is_empty() {
            return Err(Failure::new(
                "github_repository_required",
                "tag/merge selection requires GITHUB_REPOSITORY",
            ));
        }
        if env::var("GH_TOKEN").unwrap_or_default().is_empty() {
            return Err(Failure::new(
                "github_token_required",
                "tag/merge selection requires GH_TOKEN",
            ));
        }
        let query_failed = || {
            Failure::new(
                "merged_pr_lookup_failed",
                "could not resolve the merged pull request for the release commit",
            )
        };
        let output = Command::new("gh")
            .args([
                "api",
                &format!("repos/{repository}/commits/{}/pulls", self.options.head),
                "-H",
                "Accept: application/vnd.github+json",
                "--jq",
                ".[] | select(.merged_at != null) | [.html_url, .head.ref] | @tsv",
            ])
            .output()
            .map_err(|_| query_failed())?;
        if !output.status.success() {
            return Err(query_failed());
        }
        let rows = std::str::from_utf8(&output.stdout).map_err(|_| query_failed())?;
        let mut selected = Vec::new();
        for row in rows.lines().filter(|line| !line.is_empty()) {
            let (url, branch) = row.split_once('\t').unwrap_or((row, ""));
            for path in active {
                if same_binding(&binding(path, false)?, branch, url) {
                    selected.push(path.clone());
                }
            }
        }
        Ok((selected, "merged_pull_request_binding"))
    }

    fn select(&self) -> SelectionResult<Value> {
        let o = self.options;
        if !is_hex(&o.head, 40) {
            return Err(Failure::new(
                "invalid_head_revision",
                "head revision must be a full commit SHA",
            ));
        }
        if self
            .git_bytes(&["cat-file", "-e", &format!("{}^{{commit}}", o.head)])
            .is_none()
        {
            return Err(Failure::new(
                "invalid_head_revision",
                "head revision is not present in the checkout",
            ));
        }
        if let Some(report) = release::prevalidate(self)? {
            return Ok(report);
        }
        if o.event == "pull_request" && (o.pr_head_ref.is_empty() || o.pr_url.is_empty()) {
            return Err(Failure::new(
                "pull_request_identity_required",
                "pull request branch and URL are required",
            ));
        }
        let (paths, method) = if !o.contract_path.is_empty() {
            let absolute = self.root.join(&o.contract_path);
            let parent = absolute
                .parent()
                .and_then(|dir| dir.canonicalize().ok())
                .filter(|dir| dir.is_dir())
                .ok_or_else(|| {
                    Failure::new(
                        "contract_path_missing",
                        "explicit Contract path parent directory does not exist",
                    )
                })?;
            let path = parent.join(absolute.file_name().unwrap_or_default());
            if !parent.starts_with(&self.active)
                || !path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().ends_with(".contract.json"))
            {
                return Err(Failure::new(
                    "contract_path_out_of_scope",
                    "contract path must point into the active Work Item directory",
                ));
            }
            (vec![path], "explicit_contract_path")
        } else if !o.work_item_id.is_empty() {
            if !is_work_item(&o.work_item_id) {
                return Err(Failure::new(
                    "invalid_work_item_id",
                    "work_item_id is not a safe Work Item identifier",
                ));
            }
            let path = self
                .active
                .join(format!("{}.contract.json", o.work_item_id));
            if !path.is_file() && o.event == "workflow_dispatch" && o.publish_candidate == "true" {
                (
                    vec![
                        self.archive
                            .join(format!("{}.contract.json", o.work_item_id)),
                    ],
                    "archived_candidate_governance",
                )
            } else {
                (vec![path], "explicit_work_item_id")
            }
        } else if o.event == "pull_request" {
            self.select_pr(&contracts(&self.active), &contracts(&self.archive))?
        } else if o.event == "push" {
            self.select_push(&contracts(&self.active))?
        } else {
            return Err(Failure::new(
                "unsupported_event",
                "event must be pull_request, push, or workflow_dispatch",
            ));
        };
        let path = match paths.as_slice() {
            [path] => path,
            [] if o.event == "pull_request" => return Ok(self.ordinary("pull_request")),
            [] if o.event == "push" && !self.is_release_tag_push() => {
                return Ok(self.ordinary("merge"));
            }
            [] if o.event == "workflow_dispatch"
                && (o.publish_existing_tag == "true" || o.post_release_acceptance == "true") =>
            {
                return Err(Failure::new(
                    "work_item_contract_missing",
                    "the explicitly requested active Contract does not exist",
                ));
            }
            [] => {
                return Err(Failure::new(
                    "work_item_contract_unresolved",
                    "no active or exact archived Contract is explicitly bound to this event identity",
                ));
            }
            _ => {
                return Err(Failure::new(
                    "work_item_contract_ambiguous",
                    format!(
                        "multiple active Contracts are bound to this event: {}",
                        names(&paths)
                    ),
                ));
            }
        };
        let repository_id = self.repository_id()?;
        let archived = path.parent() == Some(self.archive.as_path());
        if archived {
            if !(o.event == "pull_request" && method == "archived_contract_read_only"
                || o.event == "workflow_dispatch"
                    && o.publish_candidate == "true"
                    && method == "archived_candidate_governance")
            {
                return Err(Failure::new(
                    "contract_path_out_of_scope",
                    "archived Contracts are allowed only for exact pull-request history routes",
                ));
            }
            self.validate_archive(path, contract_id(path), None, &repository_id)?;
        }
        let contract =
            self.validate_contract(path, &o.work_item_id, "contract", archived, &repository_id)?;
        release::complete(self, &contract, method, archived, &repository_id)
    }
}

pub(crate) fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    let options =
        match Options::try_parse_from(std::iter::once(OsString::from(COMMAND)).chain(arguments)) {
            Ok(options) => options,
            Err(error) => {
                let _ = error.print();
                return if error.exit_code() == 0 { 0 } else { 64 };
            }
        };
    match run_with_options(&options) {
        Ok(status) => status,
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

fn run_with_options(options: &Options) -> io::Result<i32> {
    let root = options.repo.canonicalize()?;
    let output = root.join(&options.output);
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)?;
    }
    let ctx = Context {
        active: root.join(".ai/work-items/active"),
        archive: root.join(".ai/work-items/archive"),
        options,
        root,
    };
    let (report, code) = match ctx.select() {
        Ok(report) => (report, 0),
        Err(failure) => {
            eprintln!("{}: {}", failure.code, failure.message);
            let mut report = json!({
                "schemaVersion": 1, "kind": "work_item_selection", "state": "failed",
                "failureCode": failure.code, "message": failure.message,
                "event": options.event, "headRevision": options.head,
            });
            if !failure.conflicting_active_items.is_empty() {
                report["conflictingWorkItemIds"] = json!(failure.conflicting_active_items);
                report["prHeadRef"] = json!(options.pr_head_ref);
                report["prUrl"] = json!(options.pr_url);
                report["humanDecisionRequired"] = json!(true);
                report["nextAction"] = json!(conflict_handoff::ACTION);
                report["remediation"] = json!(conflict_handoff::REMEDIATION);
                report["automaticRetry"] = json!(false);
                report["automaticRebind"] = json!(false);
                if conflict_handoff::matches(&report, &options.event, &options.head) {
                    eprintln!("{}", conflict_handoff::REMEDIATION);
                }
            }
            (report, 2)
        }
    };
    let mut bytes = serde_json::to_vec_pretty(&report)?;
    bytes.push(b'\n');
    fs::write(output, bytes)?;
    Ok(code)
}

#[cfg(test)]
mod work_item_id_grammar_tests {
    use super::is_work_item;

    #[test]
    fn native_work_item_id_grammar_matches_ascii_oracle() {
        for byte in 0u8..=127 {
            let first = (48..=57).contains(&byte)
                || (65..=90).contains(&byte)
                || (97..=122).contains(&byte);
            let tail = first || matches!(byte, 46 | 95 | 45);
            assert_eq!(is_work_item(&format!("WI-{}", char::from(byte))), first);
            assert_eq!(is_work_item(&format!("WI-A{}", char::from(byte))), tail);
        }
        for valid in ["WI-A", "WI-0", "WI-A.b_0-z"] {
            assert!(is_work_item(valid));
        }
        for invalid in [
            "", "WI-", "wi-A", "WI-.A", "WI-_A", "WI--A", "WI-日", "WI-Aé", "WI-A/", "WI-A ",
        ] {
            assert!(!is_work_item(invalid));
        }
    }
}
