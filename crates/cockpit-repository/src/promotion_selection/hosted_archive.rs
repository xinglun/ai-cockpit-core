use crate::legacy_closeout_source::{
    PinnedRoot, directory_identity, optional_read, read_regular_cap_bounded,
};
use crate::pending_parity::{HostedPendingReview, PullRequest as PendingPullRequest};
use crate::resource_lifecycle::{
    archived_contract_digest, closed_finalization_projection_kind, effective_resource_context,
    ensure_resource_finalization_base_binding, historical_finalization_recovery_at_close,
    resolve_resource_finalization_head, validate_historical_finalization,
    validate_post_merge_sync_repository_records,
};
use cap_fs_ext::DirExt;
use cockpit_core::Digest;
use cockpit_git::{GitRepository, observation_command};
use cockpit_protocol::{
    Contract, HistoricalFinalizationKind, ReleaseMode, ReleaseRequest, ResourceFinalizationContext,
    ResourceFinalizationDisposition, ResourceFinalizationPullRequestState,
    validate_resource_finalization_context, validate_resource_finalization_receipt_for,
};
use cockpit_verification::gate_plan::GatePlan;
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    env, fs,
    io::Read,
    path::{Path, PathBuf},
};

mod parity_history;
pub(super) use parity_history::{PrearchiveParityHistory, RegistrationEvidence};

#[derive(Deserialize)]
struct PullRequestEvent {
    number: u64,
    repository: EventRepository,
    pull_request: PullRequest,
}

#[derive(Deserialize)]
struct EventRepository {
    full_name: String,
    default_branch: String,
}

#[derive(Deserialize)]
struct PullRequest {
    #[serde(default)]
    draft: bool,
    number: u64,
    html_url: Option<String>,
    base: EventRevision,
    head: EventRevision,
}

#[derive(Deserialize)]
struct EventRevision {
    #[serde(rename = "ref")]
    branch: String,
    sha: String,
}

#[derive(Deserialize)]
struct PushEvent {
    repository: EventRepository,
    #[serde(rename = "ref")]
    reference: String,
    before: String,
    after: String,
    created: bool,
    deleted: bool,
    forced: bool,
}

enum HostedEvent {
    PullRequest(PullRequestEvent),
    Push(PushEvent),
}

struct EventHistory {
    non_default_pull_request: bool,
    advanced_pull_request_base: bool,
    default_push: Option<DefaultPush>,
    base: String,
    source: Option<String>,
    pending_review: Option<HostedPendingReview>,
    reviewed_contract_digest: Option<Digest>,
    reviewed_contract_base: Option<String>,
}

struct DefaultPush {
    branch: String,
    repository: String,
}

pub(super) struct HostedArchiveHistory {
    origin: ArchiveOrigin,
    tested: String,
    verified_active_receipt: Option<String>,
}

enum ArchiveOrigin {
    Event(EventHistory),
    Release(ReleaseSource),
}

struct ReleaseSource {
    tag_ref: String,
    tag_object: String,
    work_item_id: String,
    committed_records: BTreeSet<String>,
}

pub(super) enum ArchiveTiming {
    Introduced,
    FinalizedReview,
    StaleFinalized,
    InvalidPremergeFinalization,
    AlreadyPresent,
    ClosureRequired,
    Unknown,
}

pub(super) enum PendingSourceEvidence {
    Complete,
    AwaitingFinalization,
    MissingVerification,
}

impl HostedArchiveHistory {
    pub(super) fn observe(
        root: &Path,
        route: &GatePlan,
        verified_active_receipt: Option<&str>,
    ) -> Result<Option<Self>, String> {
        if route.contract_path.is_some() != route.contract_digest.is_some()
            || (route.contract_path.is_some() && route.stage != "pull_request")
            || env::var("GITHUB_ACTIONS").as_deref() != Ok("true")
        {
            return Ok(None);
        }
        let development = route.stage == "pre_ci";
        let event = match (
            route.stage.as_str(),
            env::var("GITHUB_EVENT_NAME").as_deref(),
        ) {
            ("pre_ci" | "pull_request", Ok("pull_request")) => {
                HostedEvent::PullRequest(read_event()?)
            }
            ("merge", Ok("push")) => HostedEvent::Push(read_event()?),
            _ => return Ok(None),
        };
        let tested = match (development, verified_active_receipt) {
            (true, None) | (false, Some(_)) => env::var("GITHUB_SHA"),
            (false, None) => env::var("AI_COCKPIT_GOVERNANCE_TESTED_REVISION"),
            (true, Some(_)) => return Err(invalid_event()),
        }
        .ok()
        .filter(|revision| !revision.is_empty())
        .ok_or("hosted governance is missing the tested revision bound to this job")?;
        if !revision_id(&tested)
            || env::var("GITHUB_SHA").as_deref() != Ok(tested.as_str())
            || (development && route.head_revision != tested)
        {
            return Err(invalid_event());
        }
        let git = GitRepository::discover(root).map_err(|error| error.to_string())?;
        if !git.matches_worktree_root(root) {
            return Err(invalid_event());
        }
        git.require_observation_without_project_helpers()
            .map_err(|error| error.to_string())?;
        let parents = git_read(root, &["rev-list", "--parents", "-n", "1", "HEAD"])
            .ok_or_else(invalid_event)?;
        let parents = std::str::from_utf8(&parents).map_err(|_| invalid_event())?;
        let mut commits = parents.split_ascii_whitespace();
        if commits.next() != Some(tested.as_str()) {
            return Err(invalid_event());
        }
        let parents = commits.collect::<Vec<_>>();
        let history = match event {
            HostedEvent::PullRequest(event) => {
                pull_request_history(&git, event, route, &parents, verified_active_receipt)?
            }
            HostedEvent::Push(event) if verified_active_receipt.is_none() => {
                push_history(event, route, &tested, &parents)?
            }
            HostedEvent::Push(_) => return Err(invalid_event()),
        };
        let Some(history) = history else {
            return Ok(None);
        };
        let history = Self {
            origin: ArchiveOrigin::Event(history),
            tested,
            verified_active_receipt: verified_active_receipt.map(str::to_owned),
        };
        history.require_current(root)?;
        if let Some(receipt) = verified_active_receipt {
            let route_contract = route.contract_path.as_deref().ok_or_else(invalid_event)?;
            let base_path = route_contract
                .strip_suffix(".contract.json")
                .ok_or_else(invalid_event)?;
            let summary = format!("{base_path}.summary.json");
            for record in [route_contract, summary.as_str()] {
                let source = tree_entry(root, &route.head_revision, record)
                    .filter(|entry| !entry.is_empty());
                if source.is_none() || tree_entry(root, &history.tested, record) != source {
                    return Err(
                        "hosted active Contract or Summary differs from the PR source".into(),
                    );
                }
            }
            for revision in [&route.head_revision, &history.tested] {
                if !tree_entry(root, revision, receipt).is_some_and(|entry| entry.is_empty()) {
                    return Err(
                        "hosted active verification receipt must be a same-job record".into(),
                    );
                }
            }
        }
        Ok(Some(history))
    }

    pub(super) fn observe_release(
        root: &Path,
        route: &GatePlan,
        request: &ReleaseRequest,
    ) -> Result<Self, String> {
        let invalid = || "selected release does not match its bound Git source".to_owned();
        if route.stage != "release"
            || request.mode != ReleaseMode::NormalRelease
            || request.source_revision != route.head_revision
            || !revision_id(&route.head_revision)
        {
            return Err(invalid());
        }
        let git = GitRepository::discover(root).map_err(|error| error.to_string())?;
        if !git.matches_worktree_root(root) {
            return Err(invalid());
        }
        git.require_observation_without_project_helpers()
            .map_err(|error| error.to_string())?;
        let tag = request.tag.as_deref().ok_or_else(invalid)?;
        let tag_ref = format!("refs/tags/{tag}");
        let tag_object = git_revision(root, &format!("{tag_ref}^{{tag}}")).ok_or_else(invalid)?;
        let committed = git_read(
            root,
            &["ls-tree", "-r", "-z", &route.head_revision, "--", ".ai"],
        )
        .ok_or_else(invalid)?;
        let committed_records = committed
            .split(|byte| *byte == 0)
            .filter_map(regular_tree_record)
            .map(str::to_owned)
            .collect::<BTreeSet<_>>();
        let project = super::ordinary_attached_report::ordinary_record(root, super::PROJECT)
            .ok_or_else(invalid)?;
        let source_id = if request.source_contract_path.is_some() {
            request.source_work_item_id.as_deref()
        } else {
            request.work_item_id.as_deref()
        }
        .ok_or_else(invalid)?;
        crate::validate_work_item_id(source_id).map_err(|_| invalid())?;
        let contract = route.contract_path.as_deref().ok_or_else(invalid)?;
        if !["active", "archive"]
            .iter()
            .any(|place| contract == format!(".ai/work-items/{place}/{source_id}.contract.json"))
            || !committed_records.contains(contract)
            || !committed_records.contains(super::PROJECT)
            || project["repositoryId"].as_str() != Some(request.repository_id.as_str())
        {
            return Err(invalid());
        }
        let history = Self {
            origin: ArchiveOrigin::Release(ReleaseSource {
                tag_ref,
                tag_object,
                work_item_id: source_id.to_owned(),
                committed_records,
            }),
            tested: route.head_revision.clone(),
            verified_active_receipt: None,
        };
        history.require_current(root)?;
        Ok(history)
    }

    pub(super) fn is_release(&self) -> bool {
        matches!(&self.origin, ArchiveOrigin::Release(_))
    }

    pub(super) fn selected_release_work_item(&self) -> Option<&str> {
        let ArchiveOrigin::Release(source) = &self.origin else {
            return None;
        };
        Some(&source.work_item_id)
    }

    pub(super) fn release_archive_matches_checkout(&self, root: &Path, id: &str) -> bool {
        let ArchiveOrigin::Release(source) = &self.origin else {
            return false;
        };
        let archive = format!(".ai/work-items/archive/{id}");
        let observed = [
            format!("{archive}.archive.json"),
            format!("{archive}.summary.json"),
            format!("{archive}.outcome.json"),
            format!(".ai/evidence/{id}.verification.json"),
            format!(".ai/decisions/{id}.close.json"),
            format!(".ai/decisions/{id}.finalize.json"),
            format!(".ai/decisions/{id}.finalize-recovery.json"),
            format!(".ai/decisions/{id}.resource-context.json"),
        ];
        source
            .committed_records
            .contains(&format!("{archive}.contract.json"))
            && observed
                .iter()
                .all(|path| match fs::symlink_metadata(root.join(path)) {
                    Ok(metadata) => metadata.is_file() && source.committed_records.contains(path),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        !source.committed_records.contains(path)
                    }
                    Err(_) => false,
                })
    }

    pub(super) fn active_work_item_matches_checkout(&self, root: &Path, id: &str) -> bool {
        ["contract", "summary"].into_iter().all(|record| {
            let path = format!(".ai/work-items/active/{id}.{record}.json");
            tree_entry(root, &self.tested, &path).is_some_and(|entry| !entry.is_empty())
                && super::ordinary_attached_report::ordinary_record(root, &path).is_some()
        })
    }

    pub(super) fn independent_retirement_matches_checkout(&self, root: &Path, id: &str) -> bool {
        if self.selected_release_work_item() == Some(id)
            || self
                .pending_review()
                .is_some_and(|review| review.work_item_id == id)
        {
            return false;
        }
        let archive = format!(".ai/work-items/archive/{id}");
        let mut paths = ["contract", "archive", "summary", "outcome"]
            .map(|kind| (format!("{archive}.{kind}.json"), true))
            .to_vec();
        paths.extend([
            (format!(".ai/decisions/{id}.retirement.json"), false),
            (format!(".ai/decisions/{id}.close.json"), false),
            (format!(".ai/evidence/{id}.verification.json"), false),
        ]);
        paths.into_iter().all(|(path, required)| {
            let Some(tested) = tree_entry(root, &self.tested, &path) else {
                return false;
            };
            let matches_current = match fs::symlink_metadata(root.join(&path)) {
                Ok(metadata) => metadata.is_file() && !tested.is_empty(),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    !required && tested.is_empty()
                }
                Err(_) => false,
            };
            matches_current
                && match &self.origin {
                    ArchiveOrigin::Event(event) => {
                        tree_entry(root, &event.base, &path).as_ref() == Some(&tested)
                    }
                    ArchiveOrigin::Release(_) => true,
                }
        })
    }

    pub(super) fn is_default_push(&self) -> bool {
        matches!(&self.origin, ArchiveOrigin::Event(event) if event.default_push.is_some())
    }

    pub(super) fn default_push_matches_resource(
        &self,
        context: &ResourceFinalizationContext,
    ) -> bool {
        let ArchiveOrigin::Event(event) = &self.origin else {
            return false;
        };
        event.default_push.as_ref().is_some_and(|push| {
            let prefix = format!("https://github.com/{}/pull/", push.repository);
            context.base_branch == push.branch
                && context.provider == "github"
                && context
                    .pull_request
                    .strip_prefix(&prefix)
                    .is_some_and(|number| {
                        number.bytes().all(|byte| byte.is_ascii_digit())
                            && number.parse::<u64>().is_ok_and(|number| number > 0)
                    })
        })
    }

    pub(super) fn default_push_resource_timing(
        &self,
        root: &Path,
        id: &str,
        context: &ResourceFinalizationContext,
        evidence_valid: bool,
    ) -> Option<ArchiveTiming> {
        if !self.default_push_matches_resource(context) {
            return None;
        }
        let ArchiveOrigin::Event(event) = &self.origin else {
            return None;
        };
        let archive = format!(".ai/work-items/archive/{id}");
        let finalize = format!(".ai/decisions/{id}.finalize.json");
        let close = format!(".ai/decisions/{id}.close.json");
        let binding = format!(".ai/decisions/{id}.resource-context.json");
        let evidence = format!(".ai/evidence/{id}.verification.json");
        let tested_finalize = tree_entry(root, &self.tested, &finalize)?;
        if !tree_entry(root, &self.tested, &close)?.is_empty() {
            return None;
        }
        let archive_paths = ["contract", "archive", "summary", "outcome"]
            .map(|kind| format!("{archive}.{kind}.json"));
        for path in &archive_paths {
            if tree_entry(root, &self.tested, path)?.is_empty() {
                return None;
            }
        }
        if !tested_finalize.is_empty() {
            let head = evidence_valid
                .then(|| {
                    crate::pending_parity::verified_unmerged_head(root, id, &context.base_branch)
                })
                .flatten();
            return Some(
                if head.as_deref().is_some_and(|head| {
                    GitRepository::discover(root).is_ok_and(|git| {
                        git.matches_worktree_root(root)
                            && git
                                .is_ancestor_bounded(head, &self.tested, 4096)
                                .unwrap_or(false)
                    })
                }) {
                    ArchiveTiming::StaleFinalized
                } else {
                    ArchiveTiming::InvalidPremergeFinalization
                },
            );
        }
        if !evidence_valid {
            return Some(ArchiveTiming::ClosureRequired);
        }
        if let Some(source) = event.source.as_deref()
            && matches!(
                self.timing(root, &archive_paths[0]),
                ArchiveTiming::Introduced
            )
            && archive_paths
                .iter()
                .chain([&binding, &evidence])
                .all(|path| {
                    tree_entry(root, source, path)
                        .is_some_and(|entry| tree_entry(root, &self.tested, path) == Some(entry))
                })
        {
            return Some(ArchiveTiming::Introduced);
        }
        Some(ArchiveTiming::ClosureRequired)
    }

    pub(super) fn selected_release_finalization_timing(
        &self,
        root: &Path,
        id: &str,
        context: &ResourceFinalizationContext,
        evidence_valid: bool,
    ) -> Option<ArchiveTiming> {
        if !self.is_release() || !self.release_archive_matches_checkout(root, id) {
            return None;
        }
        let finalize = format!(".ai/decisions/{id}.finalize.json");
        if tree_entry(root, &self.tested, &finalize)?.is_empty() {
            return Some(ArchiveTiming::ClosureRequired);
        }
        let historical_recovery = format!(".ai/decisions/{id}.finalize-recovery.json");
        let canonical_head = resolve_resource_finalization_head(root, id)
            .is_ok_and(|(_, path, _, sequence)| sequence == 0 && path == root.join(&finalize));
        if !canonical_head || !tree_entry(root, &self.tested, &historical_recovery)?.is_empty() {
            return Some(ArchiveTiming::InvalidPremergeFinalization);
        }
        let head = evidence_valid
            .then(|| crate::pending_parity::verified_unmerged_head(root, id, &context.base_branch))
            .flatten();
        let waiting = head.as_deref().is_some_and(|head| {
            GitRepository::discover(root).is_ok_and(|git| {
                git.matches_worktree_root(root)
                    && git
                        .is_ancestor_bounded(head, &self.tested, 4096)
                        .unwrap_or(false)
            })
        });
        Some(if waiting {
            ArchiveTiming::FinalizedReview
        } else {
            ArchiveTiming::InvalidPremergeFinalization
        })
    }

    pub(super) fn pending_review_resource_context_is_committed(
        &self,
        root: &Path,
        id: &str,
    ) -> bool {
        self.pending_review()
            .is_some_and(|review| review.work_item_id == id)
            && self.review_record_matches(
                root,
                &format!(".ai/decisions/{id}.resource-context.json"),
                true,
            )
    }

    pub(super) fn requires_explicit_archive_source_proof(&self) -> bool {
        matches!(&self.origin, ArchiveOrigin::Event(event)
            if event.advanced_pull_request_base || event.reviewed_contract_base.is_some())
    }

    pub(super) fn pending_review(&self) -> Option<&HostedPendingReview> {
        let ArchiveOrigin::Event(history) = &self.origin else {
            return None;
        };
        history.pending_review.as_ref()
    }

    pub(super) fn reviewed_archive_contract(
        &self,
        root: &Path,
        repository_id: &str,
    ) -> Option<Contract> {
        let ArchiveOrigin::Event(event) = &self.origin else {
            return None;
        };
        let review = event.pending_review.as_ref()?;
        let id = &review.work_item_id;
        let path = format!(".ai/work-items/archive/{id}.contract.json");
        if !self.review_record_matches(root, &path, true) {
            return None;
        }
        let (contract, digest) = archived_contract_digest(root, id).ok()?;
        (contract.work_item_id == *id
            && contract.repository_id == repository_id
            && event.reviewed_contract_digest.as_ref() == Some(&digest)
            && event
                .reviewed_contract_base
                .as_ref()
                .is_none_or(|base| base == &contract.base_revision))
        .then_some(contract)
    }

    pub(super) fn reviewed_archive_matches_source(&self, root: &Path, repository_id: &str) -> bool {
        let Some(review) = self.pending_review() else {
            return false;
        };
        let Some(contract) = self.reviewed_archive_contract(root, repository_id) else {
            return false;
        };
        let id = &review.work_item_id;
        self.review_record_matches(
            root,
            &format!(".ai/decisions/{id}.resource-context.json"),
            false,
        ) && effective_resource_context(root, id, &contract).is_ok_and(|context| {
            context.is_some_and(|context| {
                validate_resource_finalization_context(&context).is_ok()
                    && !context.is_provisional()
                    && context.provider == "github"
                    && context.branch == review.head_branch
                    && context.base_branch == review.base_branch
                    && context.pull_request == review.pull_request.url
            })
        })
    }

    pub(super) fn historical_open_archive_matches_source(
        &self,
        root: &Path,
        id: &str,
        repository_id: &str,
    ) -> bool {
        let Some(review) = self
            .pending_review()
            .filter(|review| review.work_item_id == id)
        else {
            return false;
        };
        let proven = || -> Option<bool> {
            let git = GitRepository::discover(root).ok()?;
            if !git.matches_worktree_root(root) {
                return Some(false);
            }
            let manifest_path = format!(".ai/work-items/archive/{id}.archive.json");
            let manifest = super::ordinary_attached_report::ordinary_record(root, &manifest_path)?;
            let archive = format!(".ai/work-items/archive/{id}");
            let mut records = vec![(".ai/project.json".to_owned(), true)];
            records.extend(
                [
                    "contract.json",
                    "summary.json",
                    "outcome.json",
                    "archive.json",
                ]
                .into_iter()
                .map(|suffix| (format!("{archive}.{suffix}"), true)),
            );
            records.push((format!("{archive}.events.jsonl"), false));
            records.push((format!(".ai/evidence/{id}.verification.json"), false));
            records.extend(
                ["close", "finalize", "finalize-recovery", "resource-context"]
                    .into_iter()
                    .map(|kind| (format!(".ai/decisions/{id}.{kind}.json"), false)),
            );
            Some(
                self.reviewed_archive_matches_source(root, repository_id)
                    && self.review_record_matches(root, ".ai/project.json", true)
                    && self.review_work_item_records_match(root, id, "archive")
                    && crate::verify_archive_manifest(root, id, &manifest).is_ok()
                    && records.iter().all(|(path, required)| {
                        crate::legacy_closeout_source::committed_record_matches(
                            &git,
                            &review.source,
                            path,
                            *required,
                        ) == Some(true)
                    }),
            )
        };
        proven().unwrap_or(false)
    }

    pub(super) fn review_work_item_records_match(
        &self,
        root: &Path,
        id: &str,
        location: &str,
    ) -> bool {
        let bundle = format!(".ai/work-items/{location}/{id}");
        ["contract", "summary"].into_iter().all(|record| {
            self.review_record_matches(root, &format!("{bundle}.{record}.json"), true)
        }) && (location != "archive"
            || ["archive", "outcome"].into_iter().all(|record| {
                self.review_record_matches(root, &format!("{bundle}.{record}.json"), true)
            }))
            && self.review_record_matches(root, &format!("{bundle}.events.jsonl"), false)
            && self.review_record_matches(
                root,
                &format!(".ai/evidence/{id}.verification.json"),
                false,
            )
            && ["close", "finalize", "finalize-recovery", "resource-context"]
                .into_iter()
                .all(|record| {
                    self.review_record_matches(
                        root,
                        &format!(".ai/decisions/{id}.{record}.json"),
                        false,
                    )
                })
    }

    pub(super) fn unchanged_historical_archive(&self, root: &Path, id: &str) -> bool {
        let ArchiveOrigin::Event(event) = &self.origin else {
            return false;
        };
        let archive = format!(".ai/work-items/archive/{id}");
        ["contract", "archive"].into_iter().all(|kind| {
            let path = format!("{archive}.{kind}.json");
            tree_entry(root, &event.base, &path).is_some_and(|entry| {
                (kind != "contract" || !entry.is_empty())
                    && tree_entry(root, &self.tested, &path).as_ref() == Some(&entry)
            })
        })
    }

    pub(super) fn unchanged_undated_archive(
        &self,
        root: &Path,
        id: &str,
        repository_id: &str,
    ) -> bool {
        const MAX_ARCHIVE_RECORD_BYTES: usize = 1024 * 1024;
        let ArchiveOrigin::Event(event) = &self.origin else {
            return false;
        };
        let Ok(git) = GitRepository::discover(root) else {
            return false;
        };
        ["contract", "archive"].into_iter().all(|kind| {
            let path = format!(".ai/work-items/archive/{id}.{kind}.json");
            let read = || -> Option<Value> {
                let entry = tree_entry(root, &event.base, &path)?;
                if tree_entry(root, &self.tested, &path)? != entry {
                    return None;
                }
                let (metadata, _) = std::str::from_utf8(&entry).ok()?.split_once('\t')?;
                let object = metadata.split_ascii_whitespace().nth(2)?;
                let blob = git.blob_bounded(object, MAX_ARCHIVE_RECORD_BYTES).ok()?;
                if !blob.success {
                    return None;
                }
                let candidate = root.join(path);
                if !fs::symlink_metadata(&candidate).ok()?.is_file()
                    || !candidate.canonicalize().ok()?.starts_with(root)
                {
                    return None;
                }
                let mut bytes = Vec::new();
                fs::File::open(candidate)
                    .ok()?
                    .take(MAX_ARCHIVE_RECORD_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)
                    .ok()?;
                if bytes != blob.stdout {
                    return None;
                }
                serde_json::from_slice(&blob.stdout).ok()
            };
            read().is_some_and(|record| {
                record["workItemId"].as_str() == Some(id)
                    && record["repositoryId"].as_str() == Some(repository_id)
                    && record.get("createdAt").is_none()
                    && record["resourceContext"].is_null()
                    && (kind != "archive" || record["state"] == "archived")
            })
        })
    }

    pub(super) fn review_record_matches(&self, root: &Path, path: &str, required: bool) -> bool {
        let Some(review) = self.pending_review() else {
            return false;
        };
        let Some(source) = tree_entry(root, &review.source, path) else {
            return false;
        };
        if tree_entry(root, &self.tested, path).as_ref() != Some(&source) {
            return false;
        }
        let candidate = root.join(path);
        match fs::symlink_metadata(&candidate) {
            Ok(metadata) => {
                metadata.is_file()
                    && !source.is_empty()
                    && candidate
                        .canonicalize()
                        .is_ok_and(|path| path.starts_with(root))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                !required && source.is_empty()
            }
            Err(_) => false,
        }
    }

    pub(super) fn pending_source_evidence(
        &self,
        root: &Path,
        id: &str,
    ) -> Option<PendingSourceEvidence> {
        let review = self
            .pending_review()
            .filter(|review| review.work_item_id == id)?;
        let archive = format!(".ai/work-items/archive/{id}");
        let contract = format!("{archive}.contract.json");
        let close = format!(".ai/decisions/{id}.close.json");
        if ![&review.source, &self.tested].into_iter().all(|revision| {
            tree_entry(root, revision, &close).is_some_and(|entry| entry.is_empty())
        }) || ![
            contract.clone(),
            format!("{archive}.archive.json"),
            format!("{archive}.summary.json"),
            format!("{archive}.outcome.json"),
        ]
        .iter()
        .all(|path| {
            let source = tree_entry(root, &review.source, path);
            source.as_ref().is_some_and(|entry| !entry.is_empty())
                && source == tree_entry(root, &self.tested, path)
        }) {
            return None;
        }
        let evidence = format!(".ai/evidence/{id}.verification.json");
        let source = tree_entry(root, &review.source, &evidence)?;
        if source != tree_entry(root, &self.tested, &evidence)? {
            return None;
        }
        match fs::symlink_metadata(root.join(evidence)) {
            Ok(metadata) if metadata.is_file() && !source.is_empty() => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && source.is_empty() => {
                return Some(PendingSourceEvidence::MissingVerification);
            }
            _ => return None,
        }
        let finalize = format!(".ai/decisions/{id}.finalize.json");
        let source_finalization = tree_entry(root, &review.source, &finalize)?;
        if source_finalization != tree_entry(root, &self.tested, &finalize)? {
            return None;
        }
        match fs::symlink_metadata(root.join(&finalize)) {
            Ok(metadata) if metadata.is_file() && !source_finalization.is_empty() => {
                Some(PendingSourceEvidence::Complete)
            }
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound
                    && source_finalization.is_empty()
                    && (matches!(self.timing(root, &contract), ArchiveTiming::Introduced)
                        || matches!(&self.origin, ArchiveOrigin::Event(history)
                            if history.advanced_pull_request_base
                                && !history.non_default_pull_request
                                && tree_entry(root, &history.base, &contract)
                                    .is_some_and(|entry| entry.is_empty()))) =>
            {
                Some(PendingSourceEvidence::AwaitingFinalization)
            }
            _ => None,
        }
    }

    pub(super) fn require_current(&self, root: &Path) -> Result<(), String> {
        let head = git_read(root, &["rev-parse", "--verify", "HEAD^{commit}"]);
        let clean = git_read(
            root,
            &[
                "status",
                "--porcelain=v1",
                "--untracked-files=all",
                "--ignored=matching",
                "-z",
                "--",
                ".ai",
                "docs",
                "cargo-metadata.json",
                "Cargo.toml",
                "Cargo.lock",
            ],
        );
        let index = git_read(
            root,
            &[
                "ls-files",
                "-v",
                "-z",
                "--",
                ".ai",
                "docs",
                "cargo-metadata.json",
                "Cargo.toml",
                "Cargo.lock",
            ],
        );
        let normal_index = index.as_deref().is_some_and(|index| {
            index
                .split(|byte| *byte == 0)
                .all(|record| record.is_empty() || record.starts_with(b"H "))
        });
        if head
            .as_deref()
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .map(str::trim)
            != Some(self.tested.as_str())
            || !clean.as_deref().is_some_and(|status| {
                governance_checkout_matches(status, self.verified_active_receipt.as_deref())
            })
            || !normal_index
        {
            return Err("hosted archive records do not match the tested checkout".into());
        }
        if let ArchiveOrigin::Release(source) = &self.origin
            && (git_revision(root, &format!("{}^{{tag}}", source.tag_ref)).as_deref()
                != Some(source.tag_object.as_str())
                || git_revision(root, &format!("{}^{{commit}}", source.tag_ref)).as_deref()
                    != Some(self.tested.as_str()))
        {
            return Err("release tag does not match the selected source checkout".into());
        }
        Ok(())
    }

    pub(super) fn is_non_default_pull_request(&self) -> bool {
        matches!(&self.origin, ArchiveOrigin::Event(history) if history.non_default_pull_request)
    }

    pub(super) fn timing(&self, root: &Path, contract: &str) -> ArchiveTiming {
        let ArchiveOrigin::Event(history) = &self.origin else {
            return ArchiveTiming::Unknown;
        };
        let Some(base) = tree_entry(root, &history.base, contract) else {
            return ArchiveTiming::Unknown;
        };
        let Some(tested) =
            tree_entry(root, &self.tested, contract).filter(|entry| !entry.is_empty())
        else {
            return ArchiveTiming::Unknown;
        };
        match history.source.as_deref() {
            Some(source) if tree_entry(root, source, contract).as_ref() == Some(&tested) => {
                if !base.is_empty() {
                    ArchiveTiming::AlreadyPresent
                } else if history.non_default_pull_request || history.advanced_pull_request_base {
                    ArchiveTiming::ClosureRequired
                } else {
                    ArchiveTiming::Introduced
                }
            }
            None if !base.is_empty() => ArchiveTiming::AlreadyPresent,
            None if history.default_push.is_some() => ArchiveTiming::ClosureRequired,
            _ => ArchiveTiming::Unknown,
        }
    }

    pub(super) fn prearchive_parity_history<'a>(
        &'a self,
        root: &Path,
        evidence: &'a str,
    ) -> Option<PrearchiveParityHistory<'a>> {
        PrearchiveParityHistory::new(root, &self.tested, evidence)
    }
}

pub(super) enum ResourceClosureProof {
    Proven,
    Unconfirmed,
    Invalid,
}

struct ClosureCheckout {
    root: PathBuf,
    pin: PinnedRoot,
    source: ClosureCheckoutSource,
}

#[derive(PartialEq, Eq)]
struct ClosureCheckoutSource {
    head: String,
    tree: String,
    reference: String,
    git: ClosureGitSource,
}

#[derive(PartialEq, Eq)]
struct ClosureGitSource {
    entry: ClosureGitEntry,
    git_dir: (PathBuf, [u64; 2]),
    common_dir: (PathBuf, [u64; 2]),
}

#[derive(PartialEq, Eq)]
enum ClosureGitEntry {
    Directory([u64; 2]),
    LinkedFile { identity: [u64; 2], digest: Digest },
}

fn closure_git_entry(root: &Path, directory: &cap_std::fs::Dir) -> Option<ClosureGitEntry> {
    use cap_fs_ext::MetadataExt as _;

    let metadata = directory.symlink_metadata(".git").ok()?;
    if metadata.is_symlink() {
        return None;
    }
    if metadata.is_dir() {
        let git_dir = directory.open_dir_nofollow(".git").ok()?;
        let identity = directory_identity(&root.join(".git"), &git_dir).ok()?;
        if identity != [metadata.dev(), metadata.ino()] {
            return None;
        }
        return Some(ClosureGitEntry::Directory(identity));
    }
    if !metadata.is_file() {
        return None;
    }
    let bytes = read_regular_cap_bounded(directory, ".git", &root.join(".git"), 4096).ok()?;
    let current = directory.symlink_metadata(".git").ok()?;
    let identity = [metadata.dev(), metadata.ino()];
    if !current.is_file() || [current.dev(), current.ino()] != identity {
        return None;
    }
    Some(ClosureGitEntry::LinkedFile {
        identity,
        digest: Digest::sha256_bytes(&bytes),
    })
}

fn closure_git_directories(root: &Path) -> Option<[(PathBuf, [u64; 2]); 2]> {
    let paths = git_read(
        root,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-dir",
            "--git-common-dir",
        ],
    )?;
    let mut paths = std::str::from_utf8(&paths).ok()?.lines();
    let mut resolve = || {
        let path = PathBuf::from(paths.next()?);
        let pin = PinnedRoot::open(&path).ok()?;
        let identity = directory_identity(&path, &pin.directory().ok()?).ok()?;
        pin.require_current().ok()?;
        Some((path, identity))
    };
    let dirs = [resolve()?, resolve()?];
    paths.next().is_none().then_some(dirs)
}

fn platform_checkout_path(requested: &Path) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    if let Ok(suffix) = requested.strip_prefix("/var") {
        use std::os::unix::fs::MetadataExt;

        let alias = Path::new("/var");
        let expected = Path::new("/private/var");
        let metadata = fs::symlink_metadata(alias).ok()?;
        let target = fs::read_link(alias).ok()?;
        if !metadata.is_symlink()
            || metadata.uid() != 0
            || (target != Path::new("private/var") && target != expected)
            || alias.canonicalize().ok()? != expected
        {
            return None;
        }
        return Some(expected.join(suffix));
    }
    Some(requested.to_path_buf())
}

fn pin_selected_checkout(requested: &Path) -> Option<(PathBuf, PinnedRoot)> {
    let candidate = platform_checkout_path(requested)?;
    let pin = PinnedRoot::open(&candidate).ok()?;
    let physical = candidate.canonicalize().ok()?;
    let identity = directory_identity(&candidate, &pin.directory().ok()?).ok()?;
    let verified = PinnedRoot::open(&physical).ok()?;
    if directory_identity(&physical, &verified.directory().ok()?).ok()? != identity {
        return None;
    }
    #[cfg(target_os = "macos")]
    if requested != candidate {
        use std::os::unix::fs::MetadataExt;

        let observed = fs::metadata(requested).ok()?;
        if !observed.is_dir() || [observed.dev(), observed.ino()] != identity {
            return None;
        }
    }
    Some((physical, verified))
}

fn existing_proof_directory(
    parent: &cap_std::fs::Dir,
    name: &str,
) -> Option<Option<cap_std::fs::Dir>> {
    match parent.symlink_metadata(name) {
        Ok(metadata) if metadata.is_dir() && !metadata.is_symlink() => {
            parent.open_dir_nofollow(name).ok().map(Some)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(None),
        _ => None,
    }
}

impl ClosureCheckout {
    fn open(
        requested: &Path,
        repository_id: &str,
        selected: Option<&HostedArchiveHistory>,
    ) -> Option<Self> {
        let (root, pin) = pin_selected_checkout(requested)?;
        let source = Self::observe(&root, &pin, repository_id, selected)?;
        Some(Self { root, pin, source })
    }

    fn observe(
        root: &Path,
        pin: &PinnedRoot,
        repository_id: &str,
        selected: Option<&HostedArchiveHistory>,
    ) -> Option<ClosureCheckoutSource> {
        let directory = pin.directory().ok()?;
        let ai = directory.open_dir_nofollow(".ai").ok()?;
        ai.open_dir_nofollow("decisions").ok()?;
        ai.open_dir_nofollow("work-items")
            .ok()?
            .open_dir_nofollow("archive")
            .ok()?;
        if let Some(evidence) = existing_proof_directory(&ai, "evidence")? {
            for child in ["observations", "external"] {
                existing_proof_directory(&evidence, child)?;
            }
        }
        let project = optional_read(root, super::PROJECT).ok()??;
        let project: Value = serde_json::from_slice(&project).ok()?;
        if project.get("repositoryId")?.as_str()? != repository_id {
            return None;
        }

        let entry = closure_git_entry(root, &directory)?;
        let git = GitRepository::discover(root).ok()?;
        if !git.matches_worktree_root(root) {
            return None;
        }
        let [git_dir, common_dir] = closure_git_directories(root)?;
        if let ClosureGitEntry::Directory(identity) = &entry
            && (git_dir != common_dir || *identity != git_dir.1)
        {
            return None;
        }
        let head = git.committed_head_bounded().ok()?;
        let tree = git_revision(root, &format!("{head}^{{tree}}"))?;
        let reference = git_read(root, &["rev-parse", "--symbolic-full-name", "HEAD"])?;
        let reference = std::str::from_utf8(&reference).ok()?.trim().to_owned();
        if reference != "HEAD" && !reference.starts_with("refs/heads/") {
            return None;
        }
        if let Some(selected) = selected {
            if head != selected.tested {
                return None;
            }
            if let ArchiveOrigin::Release(source) = &selected.origin
                && (git_revision(root, &format!("{}^{{tag}}", source.tag_ref)).as_deref()
                    != Some(source.tag_object.as_str())
                    || git_revision(root, &format!("{}^{{commit}}", source.tag_ref)).as_deref()
                        != Some(head.as_str()))
            {
                return None;
            }
        }
        if closure_git_entry(root, &directory)? != entry
            || closure_git_directories(root)? != [git_dir.clone(), common_dir.clone()]
        {
            return None;
        }
        Some(ClosureCheckoutSource {
            head,
            tree,
            reference,
            git: ClosureGitSource {
                entry,
                git_dir,
                common_dir,
            },
        })
    }

    fn require_current(
        &self,
        requested: &Path,
        repository_id: &str,
        selected: Option<&HostedArchiveHistory>,
    ) -> Option<()> {
        self.pin.require_current().ok()?;
        let (root, current) = pin_selected_checkout(requested)?;
        if root != self.root
            || directory_identity(&root, &current.directory().ok()?).ok()?
                != directory_identity(&self.root, &self.pin.directory().ok()?).ok()?
            || Self::observe(&root, &current, repository_id, selected)? != self.source
        {
            return None;
        }
        self.pin.require_current().ok()
    }
}

pub(super) fn proves_resource_closure(
    root: &Path,
    id: &str,
    repository_id: &str,
    context: &ResourceFinalizationContext,
    manifest: &Value,
    close: &Value,
    selected: Option<&HostedArchiveHistory>,
) -> ResourceClosureProof {
    let requested = root;
    let prove = || {
        let checkout = ClosureCheckout::open(requested, repository_id, selected)?;
        let root = checkout.root.as_path();
        let decisions = root.join(".ai").join("decisions");
        if !fs::symlink_metadata(&decisions).ok()?.is_dir()
            || decisions.canonicalize().ok()? != decisions
        {
            return None;
        }
        let (receipt, head, digest, sequence) =
            resolve_resource_finalization_head(root, id).ok()?;
        let canonical_head = head.canonicalize().ok()?;
        let head_record = decision_tree_path(&decisions, &canonical_head)?;
        if !fs::symlink_metadata(&head).ok()?.is_file()
            || head.file_name() != canonical_head.file_name()
        {
            return None;
        }
        let (contract, contract_digest) = archived_contract_digest(root, id).ok()?;
        if contract.repository_id != repository_id || contract.work_item_id != id {
            return None;
        }
        let revision = if let Some(selected) = selected {
            if !tree_entry(root, &selected.tested, &head_record)
                .is_some_and(|entry| !entry.is_empty())
            {
                return None;
            }
            selected.tested.clone()
        } else {
            checkout.source.head.clone()
        };
        let revalidated = close.get("historicalRevalidation").is_some();
        let revalidation = if revalidated {
            crate::historical_compatibility::load_recovery_decision(root, id, None).ok()?
        } else {
            None
        };
        let expected_digest = if revalidated {
            revalidation
                .as_ref()?
                .predecessor_finalization_contract_digest
                .as_ref()?
        } else {
            &contract_digest
        };
        validate_resource_finalization_receipt_for(
            &receipt,
            repository_id,
            id,
            Some(expected_digest),
            Some(context),
        )
        .ok()?;
        ensure_resource_finalization_base_binding(&receipt, &contract, &head).ok()?;
        crate::verify_archive_manifest(root, id, manifest).ok()?;
        let in_selected_source = |object: &str| {
            revision_id(object)
                && git_read(root, &["merge-base", "--is-ancestor", object, &revision]).is_some()
        };
        if receipt.after.pull_request != ResourceFinalizationPullRequestState::Merged
            || !in_selected_source(receipt.pull_request.merge_commit.as_deref()?)
            || receipt.post_merge_sync.as_ref().is_some_and(|sync| {
                !sync
                    .sync_pull_request
                    .merge_commit
                    .as_deref()
                    .is_some_and(in_selected_source)
            })
        {
            return None;
        }
        let projection = closed_finalization_projection_kind(
            root,
            id,
            &receipt,
            &head,
            &digest,
            sequence,
            repository_id,
        )?;
        if revalidated && projection != "contract_amendment_revalidation" {
            return None;
        }
        if let Some(selected) = selected.filter(|selected| selected.pending_review().is_some())
            && !selected.review_record_matches(root, &head_record, true)
        {
            return None;
        }
        let recovery_record = format!(".ai/decisions/{id}.finalize-recovery.json");
        let shared_primary =
            receipt.historical.as_ref().is_some_and(|historical| {
                historical.kind == HistoricalFinalizationKind::SharedWorktreeRetained
            }) || super::ordinary_attached_report::ordinary_record(root, &recovery_record)
                .is_some_and(|recovery| recovery["historicalKind"] == "shared_worktree_retained");
        if selected.is_some()
            && receipt.result.disposition == ResourceFinalizationDisposition::Retained
            && shared_primary
            && !Path::new(&receipt.worktree.path)
                .canonicalize()
                .is_ok_and(|path| path == root)
        {
            checkout.require_current(requested, repository_id, selected)?;
            return Some(ResourceClosureProof::Unconfirmed);
        }
        validate_historical_finalization(root, &receipt, &head).ok()?;
        let historical_recovery =
            historical_finalization_recovery_at_close(root, id, &receipt, &contract, close).ok()?;
        let historical_kind = receipt
            .historical
            .as_ref()
            .map(|receipt| &receipt.kind)
            .or_else(|| {
                historical_recovery
                    .as_ref()
                    .map(|receipt| &receipt.historical_kind)
            });
        match receipt.result.disposition {
            ResourceFinalizationDisposition::Deleted => {}
            ResourceFinalizationDisposition::Retained if !receipt.is_post_merge_sync() => {
                let citation = format!(".ai/decisions/{id}.finalize.json@{digest}");
                if !matches!(
                    historical_kind,
                    Some(
                        HistoricalFinalizationKind::SharedWorktreeRetained
                            | HistoricalFinalizationKind::DirectMergeNoPr
                    )
                ) && !revalidated
                    && (receipt.after.branch
                        != cockpit_protocol::ResourceFinalizationBranchState::Present
                        || !close["structuredDecision"]["evidenceRefs"]
                            .as_array()?
                            .iter()
                            .any(|reference| reference.as_str() == Some(citation.as_str())))
                {
                    return None;
                }
            }
            _ => return None,
        }
        if receipt.is_post_merge_sync() && sequence != 1 {
            return None;
        }
        validate_post_merge_sync_repository_records(root, &receipt).ok()?;
        checkout.require_current(requested, repository_id, selected)?;
        Some(ResourceClosureProof::Proven)
    };
    cockpit_git::with_read_only_observation(prove).unwrap_or(ResourceClosureProof::Invalid)
}

fn decision_tree_path(decisions: &Path, record: &Path) -> Option<String> {
    if record.parent()? != decisions {
        return None;
    }
    let name = record.file_name()?.to_str()?;
    Some(format!(".ai/decisions/{name}"))
}

fn invalid_event() -> String {
    "hosted archive event and tested commits are inconsistent".to_owned()
}

fn read_event<T: serde::de::DeserializeOwned>() -> Result<T, String> {
    const MAX_EVENT: u64 = 2 * 1024 * 1024;
    let path = env::var_os("GITHUB_EVENT_PATH").ok_or_else(invalid_event)?;
    if !fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_file()) {
        return Err(invalid_event());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_EVENT + 1).read_to_end(&mut bytes))
        .map_err(|_| invalid_event())?;
    if bytes.len() as u64 > MAX_EVENT {
        return Err(invalid_event());
    }
    serde_json::from_slice(&bytes).map_err(|_| invalid_event())
}

fn revision_id(revision: &str) -> bool {
    cockpit_core::lower_hex::has_width(revision, &[40])
}

fn event_repository_matches(repository: &EventRepository) -> bool {
    !repository.full_name.is_empty()
        && env::var("GITHUB_REPOSITORY").as_deref() == Ok(repository.full_name.as_str())
}

fn governance_checkout_matches(status: &[u8], verified_active_receipt: Option<&str>) -> bool {
    let Some(receipt) = verified_active_receipt else {
        return status.is_empty();
    };
    let untracked = format!("?? {receipt}\0");
    let ignored = format!("!! {receipt}\0");
    status == untracked.as_bytes() || status == ignored.as_bytes()
}

fn pull_request_history(
    git: &GitRepository,
    event: PullRequestEvent,
    route: &GatePlan,
    parents: &[&str],
    verified_active_receipt: Option<&str>,
) -> Result<Option<EventHistory>, String> {
    let pr = event.pull_request;
    let non_default_pull_request = pr.base.branch != event.repository.default_branch;
    let expected_ref = format!("refs/pull/{}/merge", event.number);
    if event.number == 0
        || event.number != pr.number
        || pr.head.branch.is_empty()
        || pr.base.branch.is_empty()
        || event.repository.default_branch.is_empty()
        || !event_repository_matches(&event.repository)
        || env::var("GITHUB_REF").as_deref() != Ok(expected_ref.as_str())
        || env::var("GITHUB_BASE_REF").as_deref() != Ok(pr.base.branch.as_str())
        || env::var("GITHUB_HEAD_REF").as_deref() != Ok(pr.head.branch.as_str())
        || !revision_id(&pr.base.sha)
        || !revision_id(&pr.head.sha)
        || if route.stage == "pre_ci" {
            !pr.draft
                || non_default_pull_request
                || route.contract_path.is_some()
                || route.base_revision != pr.base.sha
                || parents != [pr.base.sha.as_str(), pr.head.sha.as_str()]
        } else {
            route.head_revision != pr.head.sha
        }
    {
        return Err(invalid_event());
    }
    let tested_base = match parents {
        [base, source] if *source == pr.head.sha.as_str() && revision_id(base) => *base,
        _ => return Err(invalid_event()),
    };
    let advanced_pull_request_base = tested_base != pr.base.sha;
    if advanced_pull_request_base {
        if non_default_pull_request || route.base_revision != pr.base.sha {
            return Err(invalid_event());
        }
        if !git
            .is_ancestor_bounded(&pr.base.sha, tested_base, 4096)
            .map_err(|error| error.to_string())?
        {
            return Err(invalid_event());
        }
    }
    if let Some(receipt) = verified_active_receipt {
        let id = route
            .contract_path
            .as_deref()
            .and_then(|path| path.strip_prefix(".ai/work-items/active/"))
            .and_then(|path| path.strip_suffix(".contract.json"))
            .filter(|id| crate::validate_work_item_id(id).is_ok())
            .ok_or_else(invalid_event)?;
        if receipt != format!(".ai/evidence/{id}.verification.json") {
            return Err(invalid_event());
        }
    }
    let mut reviewed_contract_base = None;
    let pending_review = if verified_active_receipt.is_some() {
        None
    } else if let Some(contract) = route.contract_path.as_deref() {
        let Some(id) = contract
            .strip_prefix(".ai/work-items/archive/")
            .and_then(|file| file.strip_suffix(".contract.json"))
        else {
            return Ok(None);
        };
        let url = format!(
            "https://github.com/{}/pull/{}",
            event.repository.full_name, pr.number
        );
        if crate::validate_work_item_id(id).is_err() || pr.html_url.as_deref() != Some(url.as_str())
        {
            return if non_default_pull_request {
                Err(invalid_event())
            } else {
                Ok(None)
            };
        }
        if route.base_revision != pr.base.sha {
            if non_default_pull_request || !revision_id(&route.base_revision) {
                return Err(invalid_event());
            }
            if !git
                .is_ancestor_bounded(&route.base_revision, &pr.base.sha, 4096)
                .map_err(|error| error.to_string())?
            {
                return Err(
                    "archived Contract base is not bound to the validated pull request history"
                        .into(),
                );
            }
            reviewed_contract_base = Some(route.base_revision.clone());
        }
        Some(HostedPendingReview {
            work_item_id: id.to_owned(),
            base_branch: pr.base.branch,
            head_branch: pr.head.branch,
            pull_request: PendingPullRequest {
                number: pr.number,
                url,
            },
            source: pr.head.sha.clone(),
        })
    } else {
        None
    };
    let reviewed_contract_digest = match route.contract_digest.as_deref() {
        Some(digest) => Some(digest.parse::<Digest>().map_err(|_| invalid_event())?),
        None => None,
    };
    Ok(Some(EventHistory {
        non_default_pull_request,
        advanced_pull_request_base,
        default_push: None,
        base: tested_base.to_owned(),
        source: Some(pr.head.sha),
        pending_review,
        reviewed_contract_digest,
        reviewed_contract_base,
    }))
}

fn push_history(
    event: PushEvent,
    route: &GatePlan,
    tested: &str,
    parents: &[&str],
) -> Result<Option<EventHistory>, String> {
    let default = &event.repository.default_branch;
    let default_ref = format!("refs/heads/{default}");
    if default.is_empty()
        || event.reference != default_ref
        || event.created
        || event.deleted
        || event.forced
    {
        return Ok(None);
    }
    if !event_repository_matches(&event.repository)
        || env::var("GITHUB_REF").as_deref() != Ok(event.reference.as_str())
        || event.after != tested
        || route.head_revision != tested
        || !revision_id(&event.before)
    {
        return Err(invalid_event());
    }
    if parents.first().copied() != Some(event.before.as_str()) {
        return Err(invalid_event());
    }
    if route.base_revision != event.before {
        return Err(invalid_event());
    }
    let source = match parents {
        [_, source] if revision_id(source) => Some((*source).to_owned()),
        _ => None,
    };
    Ok(Some(EventHistory {
        non_default_pull_request: false,
        advanced_pull_request_base: false,
        default_push: Some(DefaultPush {
            branch: event.repository.default_branch,
            repository: event.repository.full_name,
        }),
        base: event.before,
        source,
        pending_review: None,
        reviewed_contract_digest: None,
        reviewed_contract_base: None,
    }))
}

fn tree_entry(root: &Path, revision: &str, path: &str) -> Option<Vec<u8>> {
    let entry = git_read(root, &["ls-tree", "-z", revision, "--", path])?;
    if entry.is_empty() {
        return Some(entry);
    }
    let record = entry.strip_suffix(&[0])?;
    (regular_tree_record(record)? == path).then_some(entry)
}

fn regular_tree_record(record: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(record).ok()?;
    let (object, name) = text.split_once('\t')?;
    let mut fields = object.split_ascii_whitespace();
    if name.contains('\0')
        || !matches!(fields.next()?, "100644" | "100755")
        || fields.next()? != "blob"
        || fields.next()?.len() != 40
        || fields.next().is_some()
    {
        return None;
    }
    Some(name)
}

fn git_revision(root: &Path, revision: &str) -> Option<String> {
    let bytes = git_read(root, &["rev-parse", "--verify", revision])?;
    let revision = std::str::from_utf8(&bytes).ok()?.trim();
    revision_id(revision).then(|| revision.to_owned())
}

fn git_read(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let output = observation_command()
        .args(["--no-replace-objects", "--literal-pathspecs"])
        .args(args)
        .current_dir(root)
        .output()
        .ok()?;
    output.status.success().then_some(output.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::promotion_selection::{InventoryMode, PromotionRead, collect_governance_inventory};
    use cockpit_verification::parity_inputs::PARITY_PAGES;
    use serde_json::{Value, json};
    use std::process::Command;

    #[test]
    fn hosted_active_observation_keeps_other_checkout_changes_out() {
        let receipt = ".ai/evidence/WI-0042-documentation.verification.json";
        let generated = format!("?? {receipt}\0");
        let documentation_edit = b" M docs/capabilities.md\0";

        assert!(governance_checkout_matches(b"", None));
        assert!(governance_checkout_matches(
            generated.as_bytes(),
            Some(receipt)
        ));
        assert!(!governance_checkout_matches(b"", Some(receipt)));
        assert!(!governance_checkout_matches(generated.as_bytes(), None));
        let both = [generated.as_bytes(), documentation_edit.as_slice()].concat();
        assert!(!governance_checkout_matches(&both, Some(receipt)));
    }

    #[test]
    fn selected_decision_tree_path_uses_git_separators_and_rejects_other_directories() {
        let root = Path::new("repo");
        let decisions = root.join(".ai").join("decisions");
        let name = "WI-42-fixture.finalize.json";
        assert_eq!(
            decision_tree_path(&decisions, &decisions.join(name)).as_deref(),
            Some(".ai/decisions/WI-42-fixture.finalize.json")
        );
        for invalid in [root.join(name), decisions.join("nested").join(name)] {
            assert_eq!(decision_tree_path(&decisions, &invalid), None);
        }
    }

    #[test]
    fn verified_resource_archive_in_a_pull_request_awaits_finalization() {
        without_host_git_config(
            "verified_resource_archive_in_a_pull_request_awaits_finalization",
            || assert_resource_archive_lifecycle(false),
        );
    }

    #[test]
    fn published_conditional_ledger_is_valid_during_review_and_after_resource_close() {
        without_host_git_config(
            "published_conditional_ledger_is_valid_during_review_and_after_resource_close",
            || assert_resource_archive_lifecycle(true),
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_checkout_alias_proves_the_same_closed_archive_without_following_repo_links() {
        without_host_git_config(
            "macos_checkout_alias_proves_the_same_closed_archive_without_following_repo_links",
            || assert_resource_archive_lifecycle_at(false, Some(Path::new("/var/tmp"))),
        );
    }

    fn without_host_git_config(test: &str, case: impl FnOnce()) {
        let child = std::process::Command::new(std::env::current_exe().expect("test binary"));
        let test = format!("promotion_selection::hosted_archive::tests::{test}");
        if !crate::host_git_config::ran_without_host_git_config(child, &test) {
            case();
        }
    }

    fn assert_resource_archive_lifecycle(separate_context: bool) {
        assert_resource_archive_lifecycle_at(separate_context, None);
    }

    fn assert_resource_archive_lifecycle_at(separate_context: bool, alias_base: Option<&Path>) {
        let directory = match alias_base {
            Some(base) => tempfile::tempdir_in(base),
            None => tempfile::tempdir(),
        }
        .expect("fixture checkout");
        let root = directory.path().canonicalize().expect("checkout path");
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .current_dir(&root)
                .args(args)
                .output()
                .expect("fixture Git");
            assert!(output.status.success(), "{args:?}: {output:?}");
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        let write = |path: &str, value: Value| {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
        };
        let id = "WI-961-resource-review-v1-1-4";
        let repository_id = "ordinary-resource-review";
        let url = "https://github.com/fixture/project/pull/42";
        let archive = format!(".ai/work-items/archive/{id}");
        git(&["init", "-q", "-b", "main"]);
        git(&["config", "user.name", "Governance Fixture"]);
        git(&["config", "core.autocrlf", "false"]);
        git(&["config", "user.email", "governance@example.invalid"]);
        write(".ai/project.json", json!({"repositoryId": repository_id}));
        write(
            ".ai/project/documentation-policy.json",
            json!({
                "schemaVersion": 1, "repositoryId": repository_id, "defaultProjection": "derived",
                "requiredModes": ["docs"], "requiredOperations": ["documentation.modify"],
                "preserveExistingRegistrations": true,
            }),
        );
        write(
            ".ai/project/capabilities.json",
            json!({"repositoryId": repository_id, "operationMappings": {"documentation.modify": ["docs"]}}),
        );
        for relative in PARITY_PAGES {
            let path = root.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "# Parity\n").unwrap();
        }
        let historical = "WI-962-earlier-archive";
        write(
            &format!(".ai/work-items/archive/{historical}.contract.json"),
            json!({
                "repositoryId": repository_id,
                "workItemId": historical,
                "createdAt": "2025-11-01T00:00:00Z",
            }),
        );
        let undated = "WI-963-undated-archive";
        for (kind, record) in [
            (
                "contract",
                json!({"repositoryId": repository_id, "workItemId": undated}),
            ),
            (
                "archive",
                json!({"repositoryId": repository_id, "workItemId": undated, "state": "archived"}),
            ),
        ] {
            write(
                &format!(".ai/work-items/archive/{undated}.{kind}.json"),
                record,
            );
        }
        git(&["add", "."]);
        git(&["commit", "-qm", "set up governance"]);
        let base = git(&["rev-parse", "HEAD"]);
        git(&["checkout", "-qb", "fixture/review"]);
        if separate_context {
            for page in PARITY_PAGES {
                let status = super::super::active_parity::prearchive_statuses(page)[0];
                fs::write(
                    root.join(page),
                    format!(
                        "# Parity\n| {id} | {status} | `{archive}.contract.json` `.ai/evidence/{id}.verification.json` `.ai/decisions/{id}.finalize.json` `.ai/decisions/{id}.close.json` |\n"
                    ),
                )
                .unwrap();
            }
            fs::create_dir_all(root.join("docs/work-items")).unwrap();
            for suffix in ["", ".zh-CN", ".ja"] {
                fs::write(
                    root.join(format!("docs/work-items/{id}{suffix}.md")),
                    format!("---\nworkItemId: {id}\n---\n# Resource review\n"),
                )
                .unwrap();
            }
            git(&["add", "docs"]);
            git(&[
                "commit",
                "-qm",
                "publish conditional parity rows before verification",
            ]);
        }
        let runtime_digest = cockpit_core::Digest::sha256_bytes(b"runtime");
        let context = json!({
            "provider": "github", "baseBranch": "main", "baseRemote": "origin",
            "branch": "fixture/review", "worktree": "/worktrees/fixture-review",
            "pullRequest": url,
        });
        let mut contract = json!({
            "protocolVersion": cockpit_protocol::PROTOCOL_VERSION,
            "repositoryId": repository_id, "workItemId": id,
            "createdAt": "2026-03-01T00:00:00Z", "mode": "code",
            "intent": "Update the fixture", "goal": "Validate the archived resource",
            "scope": ["src/lib.rs"], "outOfScope": [], "authority": "fixture policy",
            "risk": "normal", "acceptanceCriteria": ["Verify normal lifecycle records"],
            "requiredEvidenceClasses": ["verification"], "baseRevision": base,
            "projectProfileDigest": runtime_digest, "repositorySnapshotDigest": runtime_digest,
        });
        if !separate_context {
            contract["resourceContext"] = context.clone();
        }
        write(&format!("{archive}.contract.json"), contract);
        write(
            &format!("{archive}.summary.json"),
            json!({"changedPaths": ["src/lib.rs"]}),
        );
        write(
            &format!("{archive}.outcome.json"),
            json!({"workItemId": id, "decisionState": "green"}),
        );
        let digest = |kind| {
            cockpit_core::Digest::sha256_bytes(
                &fs::read(root.join(format!("{archive}.{kind}.json"))).unwrap(),
            )
            .to_string()
        };
        write(
            &format!("{archive}.archive.json"),
            json!({"workItemId": id, "state": "archived", "files": {
                "contractDigest": digest("contract"), "summaryDigest": digest("summary"),
                "outcomeDigest": digest("outcome")
            }}),
        );
        if separate_context {
            write(
                &format!(".ai/decisions/{id}.resource-context.json"),
                json!({
                    "schemaVersion": 1, "operation": "resource_context_binding",
                    "workItemId": id, "repositoryId": repository_id,
                    "contractDigest": digest("contract"), "archiveManifestDigest": digest("archive"),
                    "resourceContext": context, "runtimeVersion": "1.1.4",
                    "runtimeDigest": runtime_digest, "recordedAt": "2026-03-01T01:00:00Z",
                }),
            );
        }
        let verification = format!(".ai/evidence/{id}.verification.json");
        for (verified, expected) in [
            (false, "archive_incomplete"),
            (true, "awaiting_merge_close"),
        ] {
            if !verified && separate_context {
                continue;
            }
            if verified {
                write(
                    &verification,
                    json!({
                        "workItemId": id, "repositoryId": repository_id, "passed": true,
                        "runtimeVersion": "1.1.4",
                        "runtimeDigest": runtime_digest,
                    }),
                );
            }
            git(&["add", "."]);
            git(&["commit", "-qm", expected]);
            let source = git(&["rev-parse", "HEAD"]);
            git(&["checkout", "-q", "--detach", &base]);
            git(&["merge", "--no-ff", "-qm", "test pull request", &source]);
            let review_history = |source: String| HostedArchiveHistory {
                tested: git(&["rev-parse", "HEAD"]),
                verified_active_receipt: None,
                origin: ArchiveOrigin::Event(EventHistory {
                    non_default_pull_request: false,
                    advanced_pull_request_base: false,
                    default_push: None,
                    base: base.clone(),
                    source: Some(source.clone()),
                    reviewed_contract_digest: Some(digest("contract").parse().unwrap()),
                    reviewed_contract_base: None,
                    pending_review: Some(HostedPendingReview {
                        work_item_id: id.to_owned(),
                        base_branch: "main".into(),
                        head_branch: "fixture/review".into(),
                        pull_request: PendingPullRequest {
                            number: 42,
                            url: url.into(),
                        },
                        source,
                    }),
                }),
            };
            let native_review_report = |history: &HostedArchiveHistory, version: &str| {
                let projection = cockpit_git::with_read_only_observation(|| {
                    history.require_current(&root).expect("bound checkout");
                    collect_governance_inventory(
                        &root,
                        version,
                        InventoryMode::HostedArchives(history),
                    )
                })
                .expect("hosted archive inventory");
                let PromotionRead::Native(mut projection) = projection else {
                    panic!("verified hosted archive must use native governance");
                };
                projection["ordinaryAttachedReport"].take()
            };
            let release_history = |tag: &str| {
                use cockpit_verification::gate_plan::{
                    GatePlanInput, load_manifest, plan_gate_route,
                };

                let tested = git(&["rev-parse", "HEAD"]);
                git(&["tag", "-am", "fixture release", tag]);
                let manifest = fs::read(
                    Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../../tests/ci/repository_gate_manifest.json"),
                )
                .expect("read registered manifest");
                let contract_path = format!("{archive}.contract.json");
                let route = plan_gate_route(
                    &load_manifest(&manifest).expect("parse gate manifest"),
                    &GatePlanInput {
                        base_revision: base.clone(),
                        head_revision: tested.clone(),
                        stage: "release".into(),
                        risk: "high".into(),
                        manifest_digest: Digest::sha256_bytes(&manifest).to_string(),
                        contract_path: Some(contract_path.clone()),
                        contract_digest: Some(digest("contract")),
                        contract_risk: Some("high".into()),
                        changed_paths: git(&["diff", "--name-only", &base, &tested, "--"])
                            .lines()
                            .map(str::to_owned)
                            .collect(),
                        ..GatePlanInput::default()
                    },
                )
                .expect("plan tagged governance source");
                let request: ReleaseRequest = serde_json::from_value(json!({
                    "schemaVersion": 1, "mode": "normal_release", "repositoryId": repository_id,
                    "workItemId": id, "sourceRevision": tested, "headRevision": tested,
                    "baseRevision": base, "contractPath": contract_path,
                    "contractDigest": digest("contract"), "tag": tag, "version": "1.1.4",
                }))
                .expect("selected release request");
                cockpit_git::with_read_only_observation(|| {
                    HostedArchiveHistory::observe_release(&root, &route, &request)
                })
                .expect("observe selected annotated release tag")
            };
            let history = review_history(source.clone());
            cockpit_git::with_read_only_observation(|| {
                assert!(history.reviewed_archive_matches_source(&root, repository_id));
                assert!(history.review_record_matches(&root, ".ai/project.json", true));
            });
            let report = native_review_report(&history, "1.1.4");
            assert_eq!(report["inventory"][0]["lifecycleState"], expected);
            let historical_report = native_review_report(&history, "2.0.0");
            let historical_item = historical_report["inventory"]
                .as_array()
                .unwrap()
                .iter()
                .find(|record| record["workItemId"] == id)
                .expect("selected historical archive");
            assert_eq!(historical_item["classification"], "historical");
            assert_eq!(historical_item["lifecycleState"], expected);

            if verified {
                git(&["update-ref", "refs/remotes/origin/main", &base]);
                git(&[
                    "symbolic-ref",
                    "refs/remotes/origin/HEAD",
                    "refs/remotes/origin/main",
                ]);
                let context = serde_json::from_value(context.clone()).expect("review resource");
                assert!(crate::pending_parity::proves_local_unfinalized_checkout(
                    &root, id, &context, &base,
                ));
                git(&["config", "filter.tripwire.clean", "must-not-start"]);
                assert!(!crate::pending_parity::proves_local_unfinalized_checkout(
                    &root, id, &context, &base,
                ));
                git(&["config", "--unset", "filter.tripwire.clean"]);
            } else {
                assert!(
                    historical_report["findings"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|record| {
                            record["workItemId"] == id && record["code"] == "missing_evidence"
                        })
                );
            }
            assert!(report["inventory"][0].get("decisionPath").is_none());
            if verified {
                assert_eq!(report["findings"], json!([]));
            } else {
                assert_eq!(report["findings"][0]["code"], "missing_evidence");
                assert_eq!(report["findings"][0]["severity"], "error");
            }
            if !verified {
                git(&["checkout", "-q", "fixture/review"]);
                continue;
            }

            let push_history = |base: String, source: Option<String>| HostedArchiveHistory {
                tested: git(&["rev-parse", "HEAD"]),
                verified_active_receipt: None,
                origin: ArchiveOrigin::Event(EventHistory {
                    non_default_pull_request: false,
                    advanced_pull_request_base: false,
                    default_push: Some(DefaultPush {
                        branch: "main".into(),
                        repository: "fixture/project".into(),
                    }),
                    base,
                    source,
                    pending_review: None,
                    reviewed_contract_digest: None,
                    reviewed_contract_base: None,
                }),
            };
            let introduced =
                native_review_report(&push_history(base.clone(), Some(source.clone())), "1.1.4");
            assert_eq!(
                introduced["inventory"][0]["lifecycleState"],
                "awaiting_merge_close"
            );
            assert_eq!(introduced["findings"], json!([]));
            let merge = &history.tested;
            let finalize = format!(".ai/decisions/{id}.finalize.json");
            if separate_context {
                git(&["checkout", "-q", "fixture/review"]);
                write(
                    &finalize,
                    json!({
                        "schemaVersion": 1, "receiptId": "fixture-awaiting-merge", "operationId": "fixture-cleanup",
                        "repositoryId": repository_id, "workItemId": id, "provider": "github",
                        "runtimeVersion": "1.1.4", "runtimeDigest": runtime_digest,
                        "actor": "fixture operator", "authoritySource": "fixture policy",
                        "reason": "Awaiting merge of reviewed changes", "timestamp": "2026-03-01T02:00:00Z",
                        "contractDigest": digest("contract"), "resourceContext": context,
                        "pullRequest": {
                            "number": 42, "url": url, "headRevision": source,
                            "baseBranch": "main", "baseRemote": "origin", "baseRevision": base,
                        },
                        "branch": {"name": "fixture/review", "remote": "origin", "headRevision": source},
                        "worktree": {
                            "worktreeId": id, "path": "/worktrees/fixture-review",
                            "branch": "fixture/review", "headRevision": source,
                        },
                        "before": {"pullRequest": "unmerged", "branch": "present", "worktree": "clean"},
                        "after": {"pullRequest": "unmerged", "branch": "present", "worktree": "clean"},
                        "result": {"disposition": "blocked", "failureCodes": ["unmerged_pull_request"], "unknownCodes": []},
                    }),
                );
                git(&["add", &finalize]);
                git(&["commit", "-qm", "record awaiting-merge finalization"]);
                let finalized_source = git(&["rev-parse", "HEAD"]);
                git(&["checkout", "-q", "--detach", &base]);
                git(&[
                    "merge",
                    "--no-ff",
                    "-qm",
                    "test finalized pull request",
                    &finalized_source,
                ]);
                let report = native_review_report(&review_history(finalized_source), "1.1.4");
                assert_eq!(
                    report["inventory"][0]["lifecycleState"],
                    "awaiting_merge_close"
                );
                assert_eq!(report["inventory"][0]["decisionPath"], finalize);
                assert!(
                    report["inventory"][0]
                        .get("pendingParityRegistryPath")
                        .is_none()
                );
                assert_eq!(report["findings"], json!([]));
                let tag = release_history("fixture-release-waiting-close");
                let tagged_waiting = native_review_report(&tag, "1.1.4");
                assert_eq!(
                    tagged_waiting["inventory"][0]["lifecycleState"],
                    "awaiting_merge_close"
                );
                assert_eq!(tagged_waiting["inventory"][0]["decisionPath"], finalize);
                let findings = tagged_waiting["findings"].as_array().unwrap();
                assert_eq!(findings.len(), 1, "{tagged_waiting:#}");
                assert_eq!(findings[0]["workItemId"], undated);
                assert_eq!(
                    findings[0]["code"],
                    "historical_archive_evidence_unavailable"
                );
                assert_eq!(findings[0]["severity"], "error");
                let source = git(&["rev-parse", "HEAD^2"]);
                let stale =
                    native_review_report(&push_history(base.clone(), Some(source)), "1.1.4");
                assert_eq!(
                    stale["inventory"][0]["lifecycleState"],
                    "stale_awaiting_merge_close"
                );
                assert!(
                    stale["findings"].as_array().unwrap().iter().any(|finding| {
                        finding["code"] == "stale_awaiting_merge_close"
                            && finding["severity"] == "error"
                    }),
                    "{stale:#}"
                );
                let outside = git(&[
                    "commit-tree",
                    "HEAD^{tree}",
                    "-m",
                    "ordinary unrelated fixture",
                ]);
                let mut different_head: Value =
                    serde_json::from_slice(&fs::read(root.join(&finalize)).unwrap()).unwrap();
                for key in ["pullRequest", "branch", "worktree"] {
                    different_head[key]["headRevision"] = json!(outside);
                }
                write(&finalize, different_head);
                git(&["add", &finalize]);
                git(&["commit", "-qm", "record independent head fixture"]);
                let outside_tag = release_history("fixture-release-unrelated-head");
                let outside_report = native_review_report(&outside_tag, "1.1.4");
                assert_eq!(
                    outside_report["inventory"][0]["lifecycleState"],
                    "closure_missing"
                );
                assert!(
                    outside_report["findings"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|finding| {
                            finding["code"] == "invalid_premerge_finalize"
                                && finding["severity"] == "error"
                        }),
                    "{outside_report:#}"
                );
                git(&[
                    "checkout",
                    "-q",
                    "--detach",
                    "fixture-release-waiting-close^{commit}",
                ]);
                let mut invalid: Value =
                    serde_json::from_slice(&fs::read(root.join(&finalize)).unwrap()).unwrap();
                invalid["reason"] = json!("");
                write(&finalize, invalid);
                git(&["add", &finalize]);
                git(&["commit", "-qm", "record missing finalization reason"]);
                let invalid = native_review_report(
                    &push_history(git(&["rev-parse", "HEAD^"]), None),
                    "1.1.4",
                );
                assert_eq!(invalid["inventory"][0]["lifecycleState"], "closure_missing");
                assert!(
                    invalid["findings"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|finding| {
                            finding["code"] == "invalid_premerge_finalize"
                                && finding["severity"] == "error"
                        }),
                    "{invalid:#}"
                );
                let invalid_tag = release_history("fixture-release-invalid-finalize");
                let tagged_invalid = native_review_report(&invalid_tag, "1.1.4");
                assert_eq!(
                    tagged_invalid["inventory"][0]["lifecycleState"],
                    "closure_missing"
                );
                assert!(
                    tagged_invalid["findings"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|finding| {
                            finding["code"] == "invalid_premerge_finalize"
                                && finding["severity"] == "error"
                        }),
                    "{tagged_invalid:#}"
                );
                git(&["checkout", "-q", "--detach", merge]);
            }
            let finalization: cockpit_protocol::ResourceFinalizationReceipt = serde_json::from_value(json!({
                "schemaVersion": 1, "receiptId": "fixture-finalize", "operationId": "fixture-cleanup",
                "repositoryId": repository_id, "workItemId": id, "provider": "github",
                "runtimeVersion": "1.1.4", "runtimeDigest": runtime_digest,
                "actor": "fixture operator", "authoritySource": "fixture policy",
                "reason": "Normal merged resource cleanup", "timestamp": "2026-03-02T01:00:00Z",
                "contractDigest": digest("contract"), "resourceContext": context,
                "pullRequest": {
                    "number": 42, "url": url, "headRevision": source, "mergeCommit": merge,
                    "baseBranch": "main", "baseRemote": "origin", "baseRevision": base,
                },
                "branch": {"name": "fixture/review", "remote": "origin", "headRevision": source},
                "worktree": {
                    "worktreeId": id, "path": "/worktrees/fixture-review",
                    "branch": "fixture/review", "headRevision": source,
                },
                "before": {"pullRequest": "merged", "branch": "present", "worktree": "clean"},
                "after": {"pullRequest": "merged", "branch": "deleted", "worktree": "removed"},
                "result": {"disposition": "deleted", "failureCodes": [], "unknownCodes": []},
            })).expect("ordinary finalization record");
            let finalization_digest =
                cockpit_protocol::digest_json(&serde_json::to_value(&finalization).unwrap())
                    .unwrap();
            for (closed, state) in [(false, "closure_missing"), (true, "closed")] {
                if closed {
                    write(&finalize, serde_json::to_value(&finalization).unwrap());
                    write(
                        &format!(".ai/decisions/{id}.close.json"),
                        json!({
                            "workItemId": id, "repositoryId": repository_id, "state": "closed",
                            "decisionState": "confirmed", "humanDecision": "approved",
                            "resourceFinalizationHeadPath": finalize,
                            "resourceFinalizationHeadDigest": finalization_digest,
                            "resourceFinalizationSequence": 0,
                            "structuredDecision": {
                                "decision": "approved", "actor": "fixture reviewer",
                                "authoritySource": "fixture policy", "reason": "Verified resources",
                                "decidedAt": "2026-03-02T02:00:00Z",
                                "evidenceRefs": [verification], "policyRefs": ["fixture policy"],
                            },
                        }),
                    );
                    git(&["add", "."]);
                    git(&["commit", "-qm", "record verified resource closure"]);
                }
                let tested = git(&["rev-parse", "HEAD"]);
                let tag = format!("release-fixture-{state}");
                git(&["tag", "-am", "fixture release", &tag]);
                let tag_ref = format!("refs/tags/{tag}");
                let tag_object = git(&["rev-parse", &format!("{tag_ref}^{{tag}}")]);
                let report = cockpit_git::with_read_only_observation(|| {
                    let tree = git_read(&root, &["ls-tree", "-r", "-z", &tested, "--", ".ai"])
                        .expect("read selected source tree");
                    let release = HostedArchiveHistory {
                        tested,
                        verified_active_receipt: None,
                        origin: ArchiveOrigin::Release(ReleaseSource {
                            tag_ref,
                            tag_object,
                            work_item_id: id.to_owned(),
                            committed_records: tree
                                .split(|byte| *byte == 0)
                                .filter_map(regular_tree_record)
                                .map(str::to_owned)
                                .collect(),
                        }),
                    };
                    release
                        .require_current(&root)
                        .expect("bound release source");
                    collect_governance_inventory(
                        &root,
                        "1.1.4",
                        InventoryMode::HostedArchives(&release),
                    )
                })
                .expect("hosted release inventory");
                let PromotionRead::Native(projection) = report else {
                    panic!("ordinary release source must use native governance");
                };
                let report = &projection["ordinaryAttachedReport"];
                assert_eq!(report["inventory"][0]["lifecycleState"], state);
                let findings = report["findings"].as_array().unwrap();
                let selected = findings
                    .iter()
                    .filter(|finding| finding["workItemId"] == id)
                    .collect::<Vec<_>>();
                if closed {
                    assert!(selected.is_empty(), "{report:#}");
                } else {
                    assert_eq!(selected.len(), 1, "{report:#}");
                    assert_eq!(selected[0]["code"], "missing_terminal_decision");
                    assert_eq!(selected[0]["severity"], "error");
                }
                assert!(
                    findings.iter().any(|finding| {
                        finding["workItemId"] == undated
                            && finding["code"] == "historical_archive_evidence_unavailable"
                            && finding["severity"] == "error"
                    }),
                    "{report:#}"
                );
            }

            let closed_source = git(&["rev-parse", "HEAD"]);
            let unbound_push = || HostedArchiveHistory {
                tested: git(&["rev-parse", "HEAD"]),
                verified_active_receipt: None,
                origin: ArchiveOrigin::Event(EventHistory {
                    non_default_pull_request: false,
                    advanced_pull_request_base: false,
                    default_push: None,
                    base: git(&["rev-parse", "HEAD^"]),
                    source: None,
                    pending_review: None,
                    reviewed_contract_digest: None,
                    reviewed_contract_base: None,
                }),
            };
            let report = native_review_report(&unbound_push(), "1.1.4");
            assert_eq!(report["inventory"][0]["workItemId"], id);
            assert_eq!(report["inventory"][0]["lifecycleState"], "closed");
            assert_eq!(report["findings"], json!([]));

            let close_path = format!(".ai/decisions/{id}.close.json");
            #[cfg(target_os = "macos")]
            if alias_base.is_some() {
                use std::os::unix::fs::symlink;

                let close = crate::read_json(&root.join(&close_path)).unwrap();
                let manifest =
                    crate::read_json(&root.join(format!("{archive}.archive.json"))).unwrap();
                let context: ResourceFinalizationContext =
                    serde_json::from_value(context.clone()).unwrap();
                let prove = |checkout, repo, selected| {
                    proves_resource_closure(
                        checkout, id, repo, &context, &manifest, &close, selected,
                    )
                };
                assert_ne!(
                    directory.path(),
                    root.as_path(),
                    "exercise the real platform alias"
                );
                assert!(matches!(
                    prove(&root, repository_id, None),
                    ResourceClosureProof::Proven
                ));
                assert!(
                    matches!(
                        prove(directory.path(), repository_id, None),
                        ResourceClosureProof::Proven
                    ),
                    "the standard alias must produce exactly the same successful closure proof"
                );
                assert!(matches!(
                    prove(directory.path(), "different-repository", None),
                    ResourceClosureProof::Invalid
                ));

                let selected = unbound_push();
                git(&[
                    "commit",
                    "--allow-empty",
                    "-qm",
                    "synthetic source selection changed",
                ]);
                assert!(matches!(
                    prove(directory.path(), repository_id, Some(&selected)),
                    ResourceClosureProof::Invalid
                ));
                git(&["reset", "--hard", &selected.tested]);

                let parent = tempfile::tempdir().unwrap();
                let arbitrary = parent.path().join("external-alias");
                symlink(&root, &arbitrary).unwrap();
                assert!(matches!(
                    prove(&arbitrary, repository_id, None),
                    ResourceClosureProof::Invalid
                ));

                let archive_dir = root.join(".ai/work-items/archive");
                let displaced = root.join("synthetic-relocated-archive");
                fs::rename(&archive_dir, &displaced).unwrap();
                symlink(&displaced, &archive_dir).unwrap();
                assert!(matches!(
                    prove(directory.path(), repository_id, None),
                    ResourceClosureProof::Invalid
                ));
                fs::remove_file(&archive_dir).unwrap();
                fs::rename(&displaced, &archive_dir).unwrap();

                let finalization_path = root.join(&finalize);
                let displaced = root.join("synthetic-relocated-receipt");
                fs::rename(&finalization_path, &displaced).unwrap();
                symlink(&displaced, &finalization_path).unwrap();
                assert!(matches!(
                    prove(directory.path(), repository_id, None),
                    ResourceClosureProof::Invalid
                ));
                fs::remove_file(&finalization_path).unwrap();
                fs::rename(&displaced, &finalization_path).unwrap();

                let bound = ClosureCheckout::open(directory.path(), repository_id, None).unwrap();
                let linked_parent = tempfile::tempdir_in(root.parent().unwrap()).unwrap();
                let linked_root = linked_parent.path().join("linked-checkout");
                git(&[
                    "worktree",
                    "add",
                    "--detach",
                    "-q",
                    linked_root.to_str().unwrap(),
                    "HEAD",
                ]);
                let linked = ClosureCheckout::open(&linked_root, repository_id, None).unwrap();
                assert_eq!(bound.source.head, linked.source.head);
                assert_eq!(bound.source.tree, linked.source.tree);
                assert_eq!(bound.source.git.common_dir, linked.source.git.common_dir);
                assert_ne!(bound.source.git.git_dir, linked.source.git.git_dir);
                assert!(
                    bound
                        .require_current(&linked_root, repository_id, None)
                        .is_none()
                );
                git(&["worktree", "remove", linked_root.to_str().unwrap()]);

                let git_entry = root.join(".git");
                let parked_git = root.join("synthetic-original-git");
                fs::rename(&git_entry, &parked_git).unwrap();
                symlink(&parked_git, &git_entry).unwrap();
                assert!(matches!(
                    prove(directory.path(), repository_id, None),
                    ResourceClosureProof::Invalid
                ));
                fs::remove_file(&git_entry).unwrap();
                fs::rename(&parked_git, &git_entry).unwrap();
                assert!(
                    bound
                        .require_current(directory.path(), repository_id, None)
                        .is_some()
                );

                let exchange = tempfile::tempdir_in(root.parent().unwrap()).unwrap();
                let original = exchange.path().join("original");
                fs::rename(&root, &original).unwrap();
                let result = Command::new("git")
                    .args(["clone", "--quiet", "--local", "--"])
                    .arg(&original)
                    .arg(&root)
                    .output()
                    .unwrap();
                assert!(result.status.success(), "{result:?}");
                let replacement =
                    ClosureCheckout::open(directory.path(), repository_id, None).unwrap();
                assert_eq!(bound.source.head, replacement.source.head);
                assert_eq!(bound.source.tree, replacement.source.tree);
                assert!(
                    bound
                        .require_current(directory.path(), repository_id, None)
                        .is_none(),
                    "a different checkout with identical source must not replace the pinned object"
                );
                let replacement_root = exchange.path().join("replacement");
                fs::rename(&root, &replacement_root).unwrap();
                fs::rename(&original, &root).unwrap();

                let old_metadata = exchange.path().join("original-git");
                fs::rename(&git_entry, &old_metadata).unwrap();
                fs::rename(replacement_root.join(".git"), &git_entry).unwrap();
                let replacement =
                    ClosureCheckout::open(directory.path(), repository_id, None).unwrap();
                assert_eq!(bound.source.head, replacement.source.head);
                assert_eq!(bound.source.tree, replacement.source.tree);
                assert!(
                    bound
                        .require_current(directory.path(), repository_id, None)
                        .is_none(),
                    "an identical commit in a replacement Git directory must not become the pinned source"
                );
                fs::rename(&git_entry, replacement_root.join(".git")).unwrap();
                fs::rename(&old_metadata, &git_entry).unwrap();
                assert!(
                    bound
                        .require_current(directory.path(), repository_id, None)
                        .is_some()
                );
            }
            let mut close: Value =
                serde_json::from_slice(&fs::read(root.join(&close_path)).unwrap()).unwrap();
            close["resourceFinalizationHeadDigest"] = json!(cockpit_core::Digest::sha256_bytes(
                b"another finalization record"
            ));
            write(&close_path, close);
            git(&["add", &close_path]);
            git(&[
                "commit",
                "-qm",
                "record a mismatched resource closure binding",
            ]);
            let report = native_review_report(&unbound_push(), "1.1.4");
            assert_eq!(
                report["inventory"][0]["lifecycleState"],
                "archive_incomplete"
            );
            assert!(
                report["findings"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|finding| {
                        finding["workItemId"] == id
                            && finding["code"] == "resource_finalization_unverified"
                            && finding["severity"] == "error"
                    }),
                "{report}"
            );
            git(&["checkout", "-q", "--detach", &base]);
            git(&[
                "merge",
                "--no-ff",
                "-qm",
                "test closed archive",
                &closed_source,
            ]);
            let closed_review = review_history(closed_source);
            for (version, classification) in
                [("1.1.4", "current_release_cycle"), ("1.1.5", "historical")]
            {
                let report = native_review_report(&closed_review, version);
                let inventory = report["inventory"].as_array().unwrap();
                assert_eq!(inventory.len(), 3);
                assert_eq!(inventory[0]["workItemId"], id);
                assert_eq!(inventory[0]["classification"], classification);
                assert_eq!(inventory[0]["lifecycleState"], "closed");
                assert_eq!(
                    inventory[0]["decisionPath"],
                    format!(".ai/decisions/{id}.close.json")
                );
                assert_eq!(inventory[1]["workItemId"], historical);
                assert_eq!(inventory[1]["exemption"], "before_current_release_cycle");
                assert!(inventory[1].get("lifecycleState").is_none());
                assert_eq!(
                    inventory[2],
                    json!({
                        "workItemId": undated, "location": "archive", "classification": "legacy",
                        "exemption": "missing_created_at"
                    })
                );
                assert_eq!(report["findings"], json!([]));
            }

            if !separate_context {
                git(&["checkout", "-q", "--detach", &closed_review.tested]);
                git(&["reset", "--soft", &base]);
                let contract_path = format!("{archive}.contract.json");
                let manifest_path = format!("{archive}.archive.json");
                let close_path = format!(".ai/decisions/{id}.close.json");
                let read = |path| -> Value {
                    serde_json::from_slice(&fs::read(root.join(path)).unwrap()).unwrap()
                };
                let mut contract = read(&contract_path);
                contract.as_object_mut().unwrap().remove("resourceContext");
                write(&contract_path, contract);
                let mut manifest = read(&manifest_path);
                manifest["files"]["contractDigest"] = json!(digest("contract"));
                write(&manifest_path, manifest);
                let mut close = read(&close_path);
                for key in [
                    "resourceFinalizationHeadPath",
                    "resourceFinalizationHeadDigest",
                    "resourceFinalizationSequence",
                ] {
                    close.as_object_mut().unwrap().remove(key);
                }
                write(&close_path, close);
                fs::remove_file(root.join(&finalize)).unwrap();
                git(&["add", "."]);
                git(&["commit", "-qm", "record ordinary archive and close"]);
                let plain_source = git(&["rev-parse", "HEAD"]);
                git(&["checkout", "-q", "--detach", &base]);
                git(&[
                    "merge",
                    "--no-ff",
                    "-qm",
                    "test ordinary close",
                    &plain_source,
                ]);
                crate::verify_archive_manifest(&root, id, &read(&manifest_path))
                    .expect("ordinary closed fixture binds its archive bytes");
                let report = native_review_report(&review_history(plain_source), "1.1.4");
                assert_eq!(
                    report["inventory"][0]["lifecycleState"], "closed",
                    "{report:#}"
                );
                assert_eq!(report["inventory"][0]["decisionPath"], close_path);
                assert_eq!(report["findings"], json!([]));
            }
        }
    }
}
