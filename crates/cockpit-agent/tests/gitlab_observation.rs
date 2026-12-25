use std::{cell::RefCell, path::Path, process::Command};

use cockpit_agent::gitlab_observation::{
    GitlabMergeBinding, GitlabObservationUnknown as Unknown, GitlabProjectScope,
    GitlabQueryFailure, GitlabReadOnlyQuery,
};
use serde_json::{Value, json};

const ORIGIN: &str = "https://gitlab.example.invalid";
const MR: &str = "/api/v4/projects/17/merge_requests/4";
const SYNC: &str = "/api/v4/projects/17/merge_requests/5";
const BRANCH: &str = "/api/v4/projects/17/repository/branches/team%2Fdevelop";
const REF: &str = "refs/remotes/upstream/team/develop";

struct Provider {
    origin: &'static str,
    mr: Option<Value>,
    sync: Option<Value>,
    raw_mr: Option<Vec<u8>>,
    branch: Option<Value>,
    requests: RefCell<Vec<String>>,
}

impl GitlabReadOnlyQuery for Provider {
    fn authenticated_origin(&self) -> &str {
        self.origin
    }

    fn get_without_redirects(&self, path: &str) -> Result<Vec<u8>, GitlabQueryFailure> {
        self.requests.borrow_mut().push(path.into());
        if path == MR
            && let Some(bytes) = &self.raw_mr
        {
            return Ok(bytes.clone());
        }
        let response = match path {
            MR => self.mr.as_ref(),
            SYNC => self.sync.as_ref(),
            BRANCH => self.branch.as_ref(),
            _ => None,
        };
        response
            .map(|value| serde_json::to_vec(value).unwrap())
            .ok_or(GitlabQueryFailure)
    }
}

struct Checkout {
    directory: tempfile::TempDir,
    topic: String,
    merge: String,
    squash: String,
    combined: String,
    independent: String,
}

fn git(directory: &Path, args: &[&str]) -> String {
    let result = Command::new("git")
        .current_dir(directory)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(result.status.success(), "git {args:?}: {:?}", result.stderr);
    String::from_utf8(result.stdout).unwrap().trim().to_owned()
}

impl Checkout {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        git(root, &["init", "-q"]);
        let tree = git(root, &["mktree"]);
        let base = git(root, &["commit-tree", &tree, "-m", "base"]);
        let topic = git(
            root,
            &["commit-tree", &tree, "-p", &base, "-m", "reviewed topic"],
        );
        let merge = git(
            root,
            &[
                "commit-tree",
                &tree,
                "-p",
                &base,
                "-p",
                &topic,
                "-m",
                "merge",
            ],
        );
        let squash = git(root, &["commit-tree", &tree, "-p", &base, "-m", "squash"]);
        let combined = git(
            root,
            &[
                "commit-tree",
                &tree,
                "-p",
                &base,
                "-p",
                &squash,
                "-m",
                "merge squash",
            ],
        );
        let independent = git(
            root,
            &["commit-tree", &tree, "-p", &topic, "-m", "other branch"],
        );
        Self {
            directory,
            topic,
            merge,
            squash,
            combined,
            independent,
        }
    }

    fn provider(&self, tip: &str) -> Provider {
        git(self.directory.path(), &["update-ref", REF, tip]);
        Provider {
            origin: ORIGIN,
            raw_mr: None,
            sync: None,
            mr: Some(json!({
                "project_id": 17, "target_project_id": 17, "source_project_id": 39,
                "iid": 4, "source_branch": "task/source",
                "target_branch": "team/develop", "state": "merged",
                "sha": self.topic, "diff_refs": {"head_sha": self.topic},
                "merge_commit_sha": self.merge, "squash_commit_sha": null,
                "web_url": "https://other.example.invalid/example",
            })),
            branch: Some(json!({"name": "team/develop", "commit": {"id": tip}})),
            requests: RefCell::new(Vec::new()),
        }
    }

    fn observe(
        &self,
        provider: &Provider,
    ) -> Result<cockpit_agent::gitlab_observation::GitlabMergeObservation, Unknown> {
        GitlabProjectScope::new(ORIGIN, 17, "upstream", "team/develop")?.observe_merge(
            self.directory.path(),
            GitlabMergeBinding {
                source_project_id: 39,
                merge_request_iid: 4,
                reviewed_source_sha: &self.topic,
            },
            provider,
        )
    }
}

#[test]
fn provider_observes_normal_and_squash_merges_on_the_exact_target() {
    let checkout = Checkout::new();
    for (tip, merge, squash) in [
        (&checkout.merge, Some(&checkout.merge), None),
        (&checkout.squash, None, Some(&checkout.squash)),
        (
            &checkout.combined,
            Some(&checkout.combined),
            Some(&checkout.squash),
        ),
    ] {
        let mut provider = checkout.provider(tip);
        let mr = provider.mr.as_mut().unwrap();
        mr["merge_commit_sha"] = json!(merge);
        mr["squash_commit_sha"] = json!(squash);
        let observation = checkout.observe(&provider).unwrap();
        assert_eq!(observation.source_project_id, 39);
        assert_eq!(observation.reviewed_source_sha, checkout.topic);
        assert_eq!(observation.result_sha, *tip);
        assert_eq!(observation.squash_sha.as_ref(), squash);
        assert_eq!(*provider.requests.borrow(), [MR, BRANCH]);
    }
}

#[test]
fn provider_refuses_same_iid_in_wrong_projects_branch_or_reviewed_head() {
    let checkout = Checkout::new();
    for (field, value, expected) in [
        ("project_id", json!(19), Unknown::IdentityMismatch),
        ("target_project_id", json!(19), Unknown::IdentityMismatch),
        ("source_project_id", json!(17), Unknown::IdentityMismatch),
        ("iid", json!(9), Unknown::IdentityMismatch),
        ("target_branch", json!("main"), Unknown::IdentityMismatch),
        (
            "sha",
            json!(checkout.independent),
            Unknown::IdentityMismatch,
        ),
        (
            "diff_refs",
            json!({"head_sha": checkout.independent}),
            Unknown::IdentityMismatch,
        ),
        ("diff_refs", json!({}), Unknown::IncompleteResponse),
        ("state", json!("opened"), Unknown::MergeUnconfirmed),
    ] {
        let mut provider = checkout.provider(&checkout.merge);
        provider.mr.as_mut().unwrap()[field] = value;
        assert_eq!(checkout.observe(&provider), Err(expected), "{field}");
        assert_eq!(*provider.requests.borrow(), [MR]);
    }
}

#[test]
fn provider_requires_reachable_explicit_result_and_a_current_target_ref() {
    let checkout = Checkout::new();
    let mut provider = checkout.provider(&checkout.merge);
    provider.mr.as_mut().unwrap()["merge_commit_sha"] = json!(checkout.independent);
    assert_eq!(
        checkout.observe(&provider),
        Err(Unknown::ResultNotReachable)
    );
    provider.mr.as_mut().unwrap()["merge_commit_sha"] = json!(checkout.squash);
    assert_eq!(
        checkout.observe(&provider),
        Err(Unknown::RewriteUnconfirmed)
    );
    provider.mr.as_mut().unwrap()["merge_commit_sha"] = Value::Null;
    assert_eq!(
        checkout.observe(&provider),
        Err(Unknown::RewriteUnconfirmed)
    );
    provider.mr.as_mut().unwrap()["merge_commit_sha"] = json!(checkout.merge);
    provider
        .mr
        .as_mut()
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove("squash_commit_sha");
    assert_eq!(
        checkout.observe(&provider),
        Err(Unknown::IncompleteResponse)
    );
    provider.mr.as_mut().unwrap()["squash_commit_sha"] = Value::Null;
    provider.branch.as_mut().unwrap()["commit"]["id"] = json!(checkout.independent);
    assert_eq!(
        checkout.observe(&provider),
        Err(Unknown::LocalTargetUnconfirmed)
    );
}

#[test]
fn missing_provider_evidence_stays_pending_while_ordinary_git_can_prove_ancestry() {
    let checkout = Checkout::new();
    let mut provider = checkout.provider(&checkout.merge);
    provider.mr = None;
    let error = checkout.observe(&provider).unwrap_err();
    assert_eq!(error, Unknown::QueryUnavailable);
    assert!(error.next_action().contains("same merge request"));
    let repo = cockpit_git::GitRepository::discover(checkout.directory.path()).unwrap();
    assert!(
        repo.is_ancestor_bounded(&checkout.topic, &checkout.merge, 4096)
            .unwrap()
    );

    let mut provider = checkout.provider(&checkout.merge);
    provider.branch = None;
    assert_eq!(checkout.observe(&provider), Err(Unknown::QueryUnavailable));
    assert_eq!(*provider.requests.borrow(), [MR, BRANCH]);

    let mut provider = checkout.provider(&checkout.merge);
    provider.origin = "https://other.example.invalid";
    assert_eq!(
        checkout.observe(&provider),
        Err(Unknown::UntrustedConnection)
    );
    assert!(provider.requests.borrow().is_empty());
}

#[test]
fn duplicate_identity_fields_and_an_unexpected_branch_response_stay_unknown() {
    let checkout = Checkout::new();
    let mut provider = checkout.provider(&checkout.merge);
    let response = serde_json::to_string(provider.mr.as_ref().unwrap()).unwrap();
    provider.raw_mr = Some(format!("{{\"iid\":8,{}", &response[1..]).into_bytes());
    assert_eq!(
        checkout.observe(&provider),
        Err(Unknown::IncompleteResponse)
    );
    assert_eq!(*provider.requests.borrow(), [MR]);

    let mut provider = checkout.provider(&checkout.merge);
    provider.branch.as_mut().unwrap()["name"] = json!("main");
    assert_eq!(checkout.observe(&provider), Err(Unknown::IdentityMismatch));
    assert_eq!(*provider.requests.borrow(), [MR, BRANCH]);
}

#[test]
fn shared_host_observation_requires_the_bound_checkout_and_iid() {
    use cockpit_agent::gitlab_observation::{GitlabObservationHost, observe_host_merge};
    use std::num::NonZeroU64;

    let checkout = Checkout::new();
    let root = checkout.directory.path();
    let provider = checkout.provider(&checkout.merge);
    let scope = GitlabProjectScope::new(ORIGIN, 17, "upstream", "team/develop").unwrap();
    let host = GitlabObservationHost {
        synchronization: None,
        checkout: root,
        scope: &scope,
        binding: GitlabMergeBinding {
            source_project_id: 39,
            merge_request_iid: 4,
            reviewed_source_sha: &checkout.topic,
        },
        query: &provider,
    };
    let iid = NonZeroU64::new(4).unwrap();
    let pending = observe_host_merge(root, iid, None);
    assert_eq!(pending["reasonCode"], "host_unconfigured");
    assert!(pending["nextAction"].is_string());

    let other = tempfile::tempdir().unwrap();
    assert_eq!(
        observe_host_merge(other.path(), iid, Some(&host))["reasonCode"],
        "identity_mismatch"
    );
    assert_eq!(
        observe_host_merge(root, NonZeroU64::new(9).unwrap(), Some(&host))["reasonCode"],
        "identity_mismatch"
    );
    assert!(provider.requests.borrow().is_empty());

    let result = observe_host_merge(root, iid, Some(&host));
    assert_eq!(result["state"], "observed");
    assert_eq!(result["observation"]["resultSha"], checkout.merge);
    assert_eq!(*provider.requests.borrow(), [MR, BRANCH]);
}

#[test]
fn synchronization_observation_checks_two_bound_mrs_and_keeps_cleanup_separate() {
    use cockpit_agent::gitlab_observation::{
        GitlabObservationHost, GitlabSynchronizationBinding, observe_host_merge,
    };
    use std::num::NonZeroU64;

    let checkout = Checkout::new();
    let root = checkout.directory.path();
    let tree = git(root, &["mktree"]);
    let source_base = git(root, &["rev-parse", &format!("{}^1", checkout.merge)]);
    let sync_base = git(
        root,
        &[
            "commit-tree",
            &tree,
            "-p",
            &checkout.merge,
            "-m",
            "main advances",
        ],
    );
    let sync_head = &checkout.independent;
    let sync_result = git(
        root,
        &[
            "commit-tree",
            &tree,
            "-p",
            &sync_base,
            "-p",
            sync_head,
            "-m",
            "sync",
        ],
    );
    let mut provider = checkout.provider(&sync_result);
    provider.sync = Some(json!({
        "project_id": 17, "target_project_id": 17, "source_project_id": 39, "iid": 5,
        "source_branch": "task/sync", "target_branch": "team/develop", "state": "merged",
        "sha": sync_head, "diff_refs": {"head_sha": sync_head},
        "merge_commit_sha": sync_result, "squash_commit_sha": null,
        "should_remove_source_branch": true,
    }));
    let scope = GitlabProjectScope::new(ORIGIN, 17, "upstream", "team/develop").unwrap();
    let binding = GitlabSynchronizationBinding {
        merge: GitlabMergeBinding {
            source_project_id: 39,
            merge_request_iid: 5,
            reviewed_source_sha: sync_head,
        },
        source_branch: "task/source",
        sync_branch: "task/sync",
        source_base_sha: &source_base,
        sync_base_sha: &sync_base,
    };
    let observe = |provider: &Provider, synchronization| {
        let host = GitlabObservationHost {
            checkout: root,
            scope: &scope,
            binding: GitlabMergeBinding {
                source_project_id: 39,
                merge_request_iid: 4,
                reviewed_source_sha: &checkout.topic,
            },
            synchronization,
            query: provider,
        };
        observe_host_merge(root, NonZeroU64::new(4).unwrap(), Some(&host))
    };

    let single = observe(&provider, None);
    assert_eq!(
        single["synchronization"]["reasonCode"],
        "synchronization_binding_missing"
    );
    assert_eq!(*provider.requests.borrow(), [MR, BRANCH]);
    provider.requests.borrow_mut().clear();

    let chain = observe(&provider, Some(binding));
    assert_eq!(*provider.requests.borrow(), [MR, BRANCH, SYNC, BRANCH]);
    assert_eq!(chain["observation"]["resultSha"], checkout.merge);
    assert_eq!(chain["synchronization"]["state"], "observed");
    assert_eq!(
        chain["synchronization"]["observation"]["resultSha"],
        sync_result
    );
    assert_eq!(
        chain["synchronization"]["sourceLandingBaseSha"],
        source_base
    );
    assert_eq!(chain["synchronization"]["syncLandingBaseSha"], sync_base);
    assert_eq!(chain["synchronization"]["reviewedForkSha"], checkout.topic);
    assert_eq!(chain["remoteCleanup"]["state"], "unknown");
    assert!(chain["remoteCleanup"]["nextAction"].is_string());

    {
        use cockpit_agent::gitlab_observation::{
            GitlabFinalizationBinding, GitlabFinalizationHost, GitlabFinalizationTarget,
            GitlabProjectRefSubject, GitlabProjectRefWitness, GitlabRefObservation,
            GitlabRefVisibility,
        };
        use cockpit_core::Digest;
        use cockpit_protocol::{
            FinalizationEvidenceRequest, ResourceFinalizationPullRequestIdentity,
            gitlab_finalization::{GitlabFinalizationObserver, GitlabFinalizationRefState},
        };

        struct RefProvider<'a>(&'a Provider, std::cell::Cell<bool>);

        impl GitlabReadOnlyQuery for RefProvider<'_> {
            fn authenticated_origin(&self) -> &str {
                self.0.authenticated_origin()
            }

            fn authenticated_principal(&self) -> Option<&str> {
                Some("fixture-reader")
            }

            fn get_without_redirects(&self, path: &str) -> Result<Vec<u8>, GitlabQueryFailure> {
                self.0.get_without_redirects(path)
            }

            fn observe_project_ref<'a>(
                &'a self,
                subject: GitlabProjectRefSubject<'a>,
            ) -> Result<GitlabProjectRefWitness<'a>, GitlabQueryFailure> {
                assert_eq!(subject.project_id, 39);
                assert_eq!(subject.full_ref, "refs/heads/task/sync");
                Ok(GitlabProjectRefWitness {
                    subject,
                    principal: "fixture-reader",
                    visibility: if self.1.get() {
                        GitlabRefVisibility::VerifiedCompleteExactRef
                    } else {
                        GitlabRefVisibility::Unverified
                    },
                    observation: GitlabRefObservation::Absent,
                })
            }
        }

        let source_url = format!("{ORIGIN}/group/project/-/merge_requests/4");
        let sync_url = format!("{ORIGIN}/group/project/-/merge_requests/5");
        provider.mr.as_mut().unwrap()["web_url"] = json!(source_url);
        provider.sync.as_mut().unwrap()["web_url"] = json!(sync_url);
        let query = RefProvider(&provider, std::cell::Cell::new(true));
        let host = GitlabObservationHost {
            checkout: root,
            scope: &scope,
            binding: GitlabMergeBinding {
                source_project_id: 39,
                merge_request_iid: 4,
                reviewed_source_sha: &checkout.topic,
            },
            synchronization: Some(binding),
            query: &query,
        };
        let request = FinalizationEvidenceRequest {
            checkout: root,
            repository_id: "fixture-repo",
            work_item_id: "WI-FIXTURE",
            contract_digest: &Digest::sha256_bytes(b"contract"),
            plan_digest: &Digest::sha256_bytes(b"plan"),
            authorization_digest: &Digest::sha256_bytes(b"authorization"),
        };
        let authority = Authority(Some(GitlabFinalizationBinding {
            request,
            target: GitlabFinalizationTarget {
                origin: ORIGIN,
                target_project_id: NonZeroU64::new(17).unwrap(),
                source_project_id: NonZeroU64::new(39).unwrap(),
                merge_request_iid: NonZeroU64::new(4).unwrap(),
                reviewed_source_sha: &checkout.topic,
                target_ref: REF,
            },
        }));
        let source = ResourceFinalizationPullRequestIdentity {
            number: 4,
            url: source_url,
            head_revision: checkout.topic.clone(),
            base_branch: "team/develop".into(),
            base_remote: "upstream".into(),
            base_revision: source_base.clone(),
            merge_commit: Some(checkout.merge.clone()),
        };
        let synchronization = ResourceFinalizationPullRequestIdentity {
            number: 5,
            url: sync_url,
            head_revision: sync_head.clone(),
            base_branch: "team/develop".into(),
            base_remote: "upstream".into(),
            base_revision: sync_base.clone(),
            merge_commit: Some(sync_result.clone()),
        };
        let observer = GitlabFinalizationHost {
            observation: &host,
            authority: &authority,
        };
        let proof = observer
            .observe_finalization(request, &source, &synchronization)
            .unwrap();
        assert_eq!(proof.state, GitlabFinalizationRefState::ObservedAbsent);
        assert_eq!(proof.source.landed_sha, checkout.merge);
        assert_eq!(proof.synchronization.landed_sha, sync_result);
        assert!(
            observer
                .observe_finalization(
                    FinalizationEvidenceRequest {
                        work_item_id: "WI-OTHER",
                        ..request
                    },
                    &source,
                    &synchronization,
                )
                .is_none()
        );
        let wrong_url = ResourceFinalizationPullRequestIdentity {
            url: format!("{ORIGIN}/other/project/-/merge_requests/5"),
            ..synchronization.clone()
        };
        assert!(
            observer
                .observe_finalization(request, &source, &wrong_url)
                .is_none()
        );
        query.1.set(false);
        assert!(
            observer
                .observe_finalization(request, &source, &synchronization)
                .is_none()
        );
    }

    let wrong_base = GitlabSynchronizationBinding {
        sync_base_sha: &checkout.merge,
        ..binding
    };
    let result = observe(&provider, Some(wrong_base));
    assert_eq!(result["state"], "observed");
    assert_eq!(
        result["synchronization"]["reasonCode"],
        "synchronization_chain_unconfirmed"
    );

    let mut repeated_mr = binding;
    repeated_mr.merge.merge_request_iid = 4;
    let result = observe(&provider, Some(repeated_mr));
    assert_eq!(result["synchronization"]["reasonCode"], "invalid_binding");

    provider.sync.as_mut().unwrap()["source_project_id"] = json!(41);
    let result = observe(&provider, Some(binding));
    assert_eq!(result["synchronization"]["reasonCode"], "identity_mismatch");
    provider.sync.as_mut().unwrap()["source_project_id"] = json!(39);
    provider.sync.as_mut().unwrap()["source_branch"] = json!("task/other");
    let result = observe(&provider, Some(binding));
    assert_eq!(result["synchronization"]["reasonCode"], "identity_mismatch");

    let wrong_fork = git(
        root,
        &[
            "commit-tree",
            &tree,
            "-p",
            &checkout.merge,
            "-m",
            "sync after source merge",
        ],
    );
    let wrong_result = git(
        root,
        &[
            "commit-tree",
            &tree,
            "-p",
            &sync_base,
            "-p",
            &wrong_fork,
            "-m",
            "wrong fork landing",
        ],
    );
    git(root, &["update-ref", REF, &wrong_result]);
    provider.branch.as_mut().unwrap()["commit"]["id"] = json!(wrong_result);
    let response = provider.sync.as_mut().unwrap();
    response["source_branch"] = json!("task/sync");
    response["sha"] = json!(wrong_fork);
    response["diff_refs"]["head_sha"] = json!(wrong_fork);
    response["merge_commit_sha"] = json!(wrong_result);
    let wrong_fork_binding = GitlabSynchronizationBinding {
        merge: GitlabMergeBinding {
            reviewed_source_sha: &wrong_fork,
            ..binding.merge
        },
        ..binding
    };
    let result = observe(&provider, Some(wrong_fork_binding));
    assert_eq!(
        result["synchronization"]["reasonCode"],
        "synchronization_chain_unconfirmed"
    );

    provider.sync = None;
    let result = observe(&provider, Some(binding));
    assert_eq!(result["synchronization"]["reasonCode"], "query_unavailable");
    assert_eq!(result["remoteCleanup"]["state"], "unknown");
}

struct Authority<'a>(Option<cockpit_agent::gitlab_observation::GitlabFinalizationBinding<'a>>);

impl cockpit_agent::gitlab_observation::GitlabFinalizationAuthority for Authority<'_> {
    fn verified_binding(
        &self,
    ) -> Option<cockpit_agent::gitlab_observation::GitlabFinalizationBinding<'_>> {
        self.0
    }
}

#[test]
fn finalization_evidence_requires_the_exact_authorized_request_and_trusted_observation() {
    use cockpit_agent::gitlab_observation::{
        GitlabFinalizationBinding, GitlabFinalizationEvidenceError as Error,
        GitlabFinalizationTarget, GitlabObservationHost, bind_gitlab_finalization_evidence,
    };
    use cockpit_core::Digest;
    use cockpit_protocol::FinalizationEvidenceRequest;
    use std::num::NonZeroU64;

    let checkout = Checkout::new();
    let root = checkout.directory.path();
    let provider = checkout.provider(&checkout.merge);
    let scope = GitlabProjectScope::new(ORIGIN, 17, "upstream", "team/develop").unwrap();
    let host = GitlabObservationHost {
        synchronization: None,
        checkout: root,
        scope: &scope,
        binding: GitlabMergeBinding {
            source_project_id: 39,
            merge_request_iid: 4,
            reviewed_source_sha: &checkout.topic,
        },
        query: &provider,
    };
    let number = |value| NonZeroU64::new(value).unwrap();
    let contract = Digest::sha256_bytes(b"current Contract");
    let plan = Digest::sha256_bytes(b"current finalization plan");
    let authorization = Digest::sha256_bytes(b"verified finalization approval");
    let other_digest = Digest::sha256_bytes(b"other binding");
    let request = FinalizationEvidenceRequest {
        checkout: root,
        repository_id: "repo-fixture",
        work_item_id: "WI-FIXTURE",
        contract_digest: &contract,
        plan_digest: &plan,
        authorization_digest: &authorization,
    };
    let target = GitlabFinalizationTarget {
        origin: ORIGIN,
        target_project_id: number(17),
        source_project_id: number(39),
        merge_request_iid: number(4),
        reviewed_source_sha: &checkout.topic,
        target_ref: REF,
    };
    let binding = GitlabFinalizationBinding { request, target };
    assert_eq!(
        bind_gitlab_finalization_evidence(binding, None, Some(&host)).unwrap_err(),
        Error::AuthorizationUnavailable
    );
    assert_eq!(
        bind_gitlab_finalization_evidence(binding, Some(&Authority(None)), Some(&host))
            .unwrap_err(),
        Error::AuthorizationUnavailable
    );
    let authority = Authority(Some(binding));
    assert_eq!(
        bind_gitlab_finalization_evidence(binding, Some(&authority), None).unwrap_err(),
        Error::HostUnavailable
    );
    let other_checkout = tempfile::tempdir().unwrap();
    for different in [
        FinalizationEvidenceRequest {
            checkout: other_checkout.path(),
            ..request
        },
        FinalizationEvidenceRequest {
            repository_id: "other-repo",
            ..request
        },
        FinalizationEvidenceRequest {
            work_item_id: "WI-OTHER",
            ..request
        },
        FinalizationEvidenceRequest {
            contract_digest: &other_digest,
            ..request
        },
        FinalizationEvidenceRequest {
            plan_digest: &other_digest,
            ..request
        },
        FinalizationEvidenceRequest {
            authorization_digest: &other_digest,
            ..request
        },
    ] {
        assert_eq!(
            bind_gitlab_finalization_evidence(
                GitlabFinalizationBinding {
                    request: different,
                    target
                },
                Some(&authority),
                Some(&host),
            )
            .unwrap_err(),
            Error::AuthorizationMismatch
        );
    }
    for different in [
        GitlabFinalizationTarget {
            origin: "https://other.example.invalid",
            ..target
        },
        GitlabFinalizationTarget {
            target_project_id: number(18),
            ..target
        },
        GitlabFinalizationTarget {
            source_project_id: number(40),
            ..target
        },
        GitlabFinalizationTarget {
            merge_request_iid: number(5),
            ..target
        },
        GitlabFinalizationTarget {
            reviewed_source_sha: &checkout.independent,
            ..target
        },
        GitlabFinalizationTarget {
            target_ref: "refs/remotes/upstream/main",
            ..target
        },
    ] {
        let different_binding = GitlabFinalizationBinding {
            request,
            target: different,
        };
        assert_eq!(
            bind_gitlab_finalization_evidence(different_binding, Some(&authority), Some(&host))
                .unwrap_err(),
            Error::AuthorizationMismatch
        );
        assert_eq!(
            bind_gitlab_finalization_evidence(
                different_binding,
                Some(&Authority(Some(different_binding))),
                Some(&host),
            )
            .unwrap_err(),
            Error::HostBindingMismatch
        );
    }
    let wrong_checkout_host = GitlabObservationHost {
        checkout: other_checkout.path(),
        ..host
    };
    assert_eq!(
        bind_gitlab_finalization_evidence(binding, Some(&authority), Some(&wrong_checkout_host))
            .unwrap_err(),
        Error::HostBindingMismatch
    );
    assert!(provider.requests.borrow().is_empty());

    let evidence = bind_gitlab_finalization_evidence(binding, Some(&authority), Some(&host))
        .expect("verified facts may be bound to the already-authorized request");
    assert_eq!(evidence.binding(), binding);
    assert_eq!(evidence.observation().result_sha, checkout.merge);
    assert_eq!(*provider.requests.borrow(), [MR, BRANCH]);

    let mut unconfirmed = checkout.provider(&checkout.merge);
    unconfirmed.mr.as_mut().unwrap()["state"] = json!("opened");
    let open_host = GitlabObservationHost {
        query: &unconfirmed,
        ..host
    };
    assert_eq!(
        bind_gitlab_finalization_evidence(binding, Some(&authority), Some(&open_host)).unwrap_err(),
        Error::ObservationUnconfirmed(Unknown::MergeUnconfirmed)
    );
}
