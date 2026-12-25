use cockpit_git::{GitRepository, RemoteBranchObservation, RemoteBranchUnknown};
use cockpit_protocol::{ResourceFinalizationReceipt, superseded_review::HostedReview};
use serde_json::{Value, json};
use std::path::Path;

pub(crate) fn observe_verified_finalization(root: &Path, verified: &Value) -> Value {
    let git = GitRepository::discover(root).ok();
    observe_finalization(
        verified,
        |remote| git.as_ref()?.unique_fetch_remote_url(remote),
        |remote, url, full_ref| {
            git.as_ref().map_or(
                RemoteBranchObservation::Unknown(RemoteBranchUnknown::Transport),
                |git| git.observe_bound_remote_branch(remote, url, full_ref),
            )
        },
    )
}

fn observe_finalization(
    verified: &Value,
    fetch_url: impl FnOnce(&str) -> Option<String>,
    observe: impl FnOnce(&str, &str, &str) -> RemoteBranchObservation,
) -> Value {
    if verified["state"] != "verified" || verified["historical"] == true {
        return json!({"state": "no_current_binding", "deletionVerified": false});
    }
    let Ok(receipt) =
        serde_json::from_value::<ResourceFinalizationReceipt>(verified["receipt"].clone())
    else {
        return json!({"state": "no_current_binding", "deletionVerified": false});
    };
    if receipt.historical.is_some() {
        return json!({"state": "no_current_binding", "deletionVerified": false});
    }
    let (Some(sync), Some(context)) = (&receipt.post_merge_sync, &receipt.resource_context) else {
        return json!({"state": "no_distinct_remote_binding", "deletionVerified": false});
    };
    if sync.sync_pull_request.base_remote != context.base_remote {
        return json!({"state": "remote_binding_changed", "deletionVerified": false});
    }
    observe_bound_remote(
        RemoteBinding {
            provider: &receipt.provider,
            remote: &context.base_remote,
            source_url: &context.pull_request,
            review_url: &sync.sync_pull_request.url,
            full_ref: &sync.remote_branch_ref,
            expected_oid: &sync.sync_pull_request.head_revision,
            local_branch: &receipt.branch.name,
        },
        fetch_url,
        observe,
    )
}

struct RemoteBinding<'a> {
    provider: &'a str,
    remote: &'a str,
    source_url: &'a str,
    review_url: &'a str,
    full_ref: &'a str,
    expected_oid: &'a str,
    local_branch: &'a str,
}

fn observe_bound_remote(
    binding: RemoteBinding<'_>,
    fetch_url: impl FnOnce(&str) -> Option<String>,
    observe: impl FnOnce(&str, &str, &str) -> RemoteBranchObservation,
) -> Value {
    let RemoteBinding {
        provider,
        remote,
        source_url,
        review_url,
        full_ref,
        expected_oid,
        local_branch,
    } = binding;
    let Some(review) = HostedReview::parse(provider, review_url) else {
        return json!({"state": "remote_binding_changed", "deletionVerified": false});
    };
    let Some(source) = HostedReview::parse(provider, source_url) else {
        return json!({"state": "remote_binding_changed", "deletionVerified": false});
    };
    let Some(url) = fetch_url(remote)
        .filter(|url| review.same_project(&source) && review.matches_configured_fetch_url(url))
    else {
        return json!({"state": "remote_binding_changed", "deletionVerified": false});
    };
    let (state, oid) = match observe(remote, &url, full_ref) {
        RemoteBranchObservation::Present { oid } if oid == expected_oid => {
            ("present_at_bound_revision", Some(oid))
        }
        RemoteBranchObservation::Present { oid } => ("present_at_different_revision", Some(oid)),
        RemoteBranchObservation::NotAdvertised => ("not_advertised", None),
        RemoteBranchObservation::Unknown(RemoteBranchUnknown::RemoteBindingChanged) => {
            ("remote_binding_changed", None)
        }
        RemoteBranchObservation::Unknown(_) => ("unknown", None),
    };
    json!({
        "state": state,
        "remoteRef": full_ref,
        "localBranch": local_branch,
        "expectedRevision": expected_oid,
        "observedRevision": oid,
        "deletionVerified": false
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosted_cleanup_observation_does_not_contact_a_remote_without_current_verified_evidence() {
        for value in [
            json!({"state": "historical_verified"}),
            json!({"state": "verified", "historical": true}),
            json!({"state": "verified", "receipt": {"postMergeSync": {"remoteBranchRef": "refs/heads/customer"}}}),
        ] {
            assert_eq!(
                observe_finalization(
                    &value,
                    |_| panic!("unbound configuration"),
                    |_, _, _| panic!("unbound transport"),
                ),
                json!({"state": "no_current_binding", "deletionVerified": false})
            );
        }
    }
    #[test]
    fn hosted_cleanup_observation_uses_each_projects_transport_and_separate_branch() {
        for (provider, source_url, review_url, endpoint) in [
            (
                "github",
                "https://github.com/example/testing/pull/1",
                "https://github.com/example/testing/pull/2",
                "https://github.com/example/testing.git",
            ),
            (
                "gitlab",
                "https://forge.example.invalid/example/nested/testing/-/merge_requests/1",
                "https://forge.example.invalid/example/nested/testing/-/merge_requests/2",
                "https://forge.example.invalid/example/nested/testing.git",
            ),
        ] {
            let binding = || RemoteBinding {
                provider,
                remote: "team-remote",
                source_url,
                review_url,
                full_ref: "refs/heads/reviewed-remote",
                expected_oid: "bound",
                local_branch: "local-window",
            };
            let report = observe_bound_remote(
                binding(),
                |remote| {
                    assert_eq!(remote, "team-remote");
                    Some(endpoint.into())
                },
                |remote, url, full_ref| {
                    assert_eq!(
                        (remote, url, full_ref),
                        ("team-remote", endpoint, "refs/heads/reviewed-remote")
                    );
                    RemoteBranchObservation::NotAdvertised
                },
            );
            assert_eq!(report["state"], "not_advertised");
            assert_eq!(report["localBranch"], "local-window");
            assert_eq!(report["deletionVerified"], false);
            assert_eq!(
                observe_bound_remote(
                    binding(),
                    |_| Some("https://other.example.invalid/wrong/project.git".into()),
                    |_, _, _| panic!("refused endpoint must not be contacted"),
                )["state"],
                "remote_binding_changed",
            );
            assert_eq!(
                observe_bound_remote(
                    binding(),
                    |_| Some(endpoint.into()),
                    |_, _, _| RemoteBranchObservation::Present {
                        oid: "new-tip".into()
                    },
                )["state"],
                "present_at_different_revision",
            );
        }
    }
}
